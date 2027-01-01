//! Live receive for a window: audio in, spectrum lines and text out.
//!
//! [`Receiver::start`] runs one source on its own thread and hands every
//! [`Heard`] to a sink. Nothing here opens a radio, so it cannot key one.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathom_stream::{Event, Payload, StreamClient, StreamRequest};
use fathomdigital_audio::{open_input, samples_for, SpscRing};
use fathomdigital_core::{quantize_db, ModeDecoder, ModeEncoder, ModeError, SampleRate};
use fathomdigital_dsp::{power_db, Spectrum};
use fathomdigital_modes::ale::{AleEncoder, AleReceiver, Call, Kind};
use fathomdigital_modes::ax100::{self, Ax100Encoder, Ax100Receiver};
use fathomdigital_modes::freedv::{self, VoiceEvent, VoiceReceiver, SPEECH_HZ};
use fathomdigital_modes::ft::decode::Depth;
use fathomdigital_modes::ft::known::Expected;
use fathomdigital_modes::ft::{FtEncoder, FtMode};
use fathomdigital_modes::funcube::{made_up, FuncubeEncoder, FuncubeReceiver, Report};
use fathomdigital_modes::hades::{self, HadesEncoder, HadesReceiver};
use fathomdigital_modes::hell::{HellConfig, HellEncoder, HellKind, HellReceiver};
use fathomdigital_modes::jt::{Jt, JtEncoder};
use fathomdigital_modes::navtex::{self, NavtexReceiver};
use fathomdigital_modes::packet::audio::PacketDemodulator;
use fathomdigital_modes::packet::stations::Stations;
use fathomdigital_modes::packet::{self, describe};
use fathomdigital_modes::pocsag;
use fathomdigital_modes::pocsag::{PocsagEncoder, PocsagReceiver, PocsagSpeed, Sent};
use fathomdigital_modes::psk::{PskConfig, PskDecoder, PskEncoder, PskSpeed};
use fathomdigital_modes::psk_find::PskFinder;
use fathomdigital_modes::rsid;
use fathomdigital_modes::rtty::{RttyConfig, RttyDecoder, RttyEncoder, RttySpeed};
use fathomdigital_modes::rtty_find::{Found, RttyFinder};
use fathomdigital_modes::sitor::{SitorConfig, SitorDecoder};
use fathomdigital_modes::ssdv::{self, Album};
use fathomdigital_modes::sstv::{self, PictureEvent, SstvMode, SstvReceiver};
use fathomdigital_modes::tones::{
    TonesConfig, TonesDecoder, TonesEncoder, TonesFinder, TonesSignal,
};
use fathomdigital_modes::wefax::{self, Density, End, FaxEvent, FaxReceiver, Sending};
use fathomdigital_modes::wspr::WsprEncoder;
use fathomdigital_modes::wwv::{self, Lock, Notes, Second, Station, TimeEvent, TimeReceiver};
use fathomdigital_modes::{
    ft_mode, jt_mode, open_encoder, packet_speed, psk_config, rtty_speed, tones_config,
};
use serde::{Deserialize, Serialize};

use crate::base64;
use crate::periods::{PeriodMode, PeriodReader};
use crate::recording::{Recorder, Recording};
use crate::speaker::{RadioOutput, Speaker};
use crate::stations::{self, StationNews};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);
/// Spectrum lines a second.
const LINES: u32 = 12;
/// Highest audio frequency shown.
const TOP_HZ: f32 = 4_000.0;
/// The most a wide receiver can be shown and read of.
const WIDEST_HZ: f64 = 9_000.0;
/// Range of a spectrum line, around the noise floor.
const BELOW_FLOOR_DB: f32 = 6.0;
const ABOVE_FLOOR_DB: f32 = 54.0;
/// Silence after a file, in which the last period can be read.
const AFTER_FILE: Duration = Duration::from_secs(3);
/// Below this there is no receiver on the input: it is muted or unplugged.
const SILENT_DB: f32 = -100.0;
/// Noise floor to draw with until one has been measured.
const FIRST_FLOOR_DB: f32 = -70.0;

/// Farthest that the periods can be moved from this computer's clock. More is
/// a clock to set, not to work around.
pub const MAX_CLOCK_MS: i64 = 7_000;

/// Where the audio comes from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// A sound device, or the default one.
    Device { name: Option<String> },
    /// A receive stream another Fathom program offers on this computer.
    Stream { addr: SocketAddr },
    /// The same by its name, wherever it is now.
    Named { name: String },
    /// Made-up signals, to try the window without a radio.
    Test,
    /// A WAV file, at the speed it was recorded.
    File { path: PathBuf },
}

/// The address of the receive stream with this name.
pub fn named(name: &str) -> Result<SocketAddr, String> {
    let dir = fathom_stream::streams_dir().ok_or("this user has no data folder")?;
    fathom_stream::find_stream(&dir, name)
        .map(|one| one.addr)
        .map_err(|e| e.to_string())
}

/// A receive stream that runs on this computer and has a name.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AudioStream {
    pub name: String,
    /// The program that offers it.
    pub from: String,
    pub rate_hz: u32,
}

/// The receive streams with audio that run and have a name.
#[must_use]
pub fn audio_streams() -> Vec<AudioStream> {
    fathom_stream::streams_dir()
        .map(|dir| streams_in(&dir, Payload::Audio))
        .unwrap_or_default()
}

/// The receive streams with I/Q, for the scope.
#[must_use]
pub fn band_streams() -> Vec<AudioStream> {
    fathom_stream::streams_dir()
        .map(|dir| streams_in(&dir, Payload::Iq))
        .unwrap_or_default()
}

fn streams_in(dir: &Path, payload: Payload) -> Vec<AudioStream> {
    fathom_stream::named_streams(dir)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|one| {
            Some(AudioStream {
                rate_hz: one.rate(payload)?,
                name: one.name,
                from: one.from,
            })
        })
        .collect()
}

/// How a chart is sent that is started by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct FaxStart {
    /// The index of cooperation, 576 or 288.
    pub ioc: u32,
    /// Lines a minute.
    pub lpm: u32,
}

/// What to read in the audio.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reading {
    /// Every PSK signal at once.
    FindPsk,
    /// Every RTTY signal at once.
    FindRtty,
    /// Every DominoEX, THOR and MFSK signal at once.
    FindTones {
        /// The sideband turns their tones upside down.
        #[serde(default)]
        reverse: bool,
    },
    /// One signal at a chosen place.
    One {
        mode: String,
        center_hz: Option<f64>,
        shift_hz: Option<f64>,
        #[serde(default)]
        reverse: bool,
        /// Begin with what came after the [`Heard::Announced`] of this time,
        /// while it is still kept.
        #[serde(default)]
        since_ms: Option<i64>,
    },
    /// Packet at `packet-300`, `packet-9600`, `bpsk-1200` or another speed.
    Packet {
        mode: String,
        /// Where the carrier of BPSK is, or the usual place.
        #[serde(default)]
        center_hz: Option<f64>,
    },
    /// Every signal of `ft8`, `ft4`, `wspr`, `jt65-a` and the like, period by
    /// period.
    Periods {
        mode: String,
        /// `fast`, `normal` or `deep`.
        depth: String,
        /// What to add to this computer's clock to get UTC.
        #[serde(default)]
        clock_ms: i64,
        /// Lowest tone of the signals to look closer at, in audio hertz.
        #[serde(default)]
        focus_hz: Option<f64>,
        /// How far up to look, for a receiver wider than the usual 4 kHz.
        #[serde(default)]
        top_hz: Option<f64>,
        /// Whom a message at that place is expected to name.
        #[serde(default)]
        expect: Expected,
    },
    /// POCSAG pages at any speed. There is no way to send them.
    Pages,
    /// Calls and short messages between ALE stations. There is no way to send
    /// them.
    Calls,
    /// Frames of the FUNcube satellites. There is no way to send them.
    Telemetry,
    /// Frames of satellites with an AX.100 radio, at every speed. There is no
    /// way to send them.
    Frames,
    /// Packets of the satellites of AMSAT-EA, at every speed. There is no way
    /// to send them.
    Hades,
    /// Slow-scan pictures in every format.
    Pictures,
    /// Digital pictures, HamDRM, in every form.
    Hamdrm,
    /// Weather charts.
    Fax {
        /// A new number is an order: to start a chart that is being sent
        /// already, or without `start` to end the one under way.
        #[serde(default)]
        order: u32,
        #[serde(default)]
        start: Option<FaxStart>,
    },
    /// The time signals of WWV and WWVH.
    Time {
        /// Where the radio is tuned. Another place starts over.
        #[serde(default)]
        dial_hz: Option<u64>,
    },
    /// Hell: letters to be read by eye.
    Letters {
        center_hz: f64,
        /// One of the kinds of Hell. Feld-Hell when absent.
        #[serde(default = "feld_hell")]
        mode: String,
    },
    /// FreeDV digital voice. There is no way to send it.
    Voice {
        /// The sound output to play the speech on. Without one it is silent.
        #[serde(default)]
        speaker: Option<String>,
        /// The output that feeds the radio, where it is never played.
        #[serde(default)]
        radio: Option<RadioOutput>,
    },
    /// The messages of `navtex`, or the text of `sitor-b`. These are safety
    /// broadcasts, so there is no way to send them.
    Broadcast {
        mode: String,
        center_hz: Option<f64>,
        #[serde(default)]
        reverse: bool,
    },
}

impl Reading {
    /// The operator's own call, for messages that are expected to name it.
    #[must_use]
    pub fn for_call(mut self, call: Option<&str>) -> Self {
        if let Self::Periods { expect, .. } = &mut self {
            expect.mine = call.map(str::to_string);
        }
        self
    }
}

/// A message told early is the same one when it is this near.
const SAME_PLACE_HZ: f32 = 10.0;

/// One message of a period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Message {
    /// Names it, and its place on the waterfall until the next period.
    pub id: u32,
    pub text: String,
    /// In 2500 Hz.
    pub snr_db: f32,
    /// How much later than usual it started, in seconds.
    pub dt_s: f32,
    /// Its lowest tone, in audio hertz.
    pub freq_hz: f32,
    /// How much its frequency rose from start to end, in hertz, where that is
    /// known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift_hz: Option<f32>,
    /// How clearly its tones stand out, from 0 to 1.
    pub quality: f32,
    /// It was told before the period was over.
    pub early: bool,
    /// Read only after stronger signals were taken out of the audio.
    pub subtracted: bool,
    /// The least certain bits were tried out.
    pub guessed: bool,
    /// Read only by the closer look at the chosen place.
    pub focused: bool,
    /// Part of it was assumed, from what is known of the contact.
    pub assumed: bool,
    /// Read only by adding an earlier period to this one.
    pub combined: bool,
}

/// What the receiver has to say.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Heard {
    /// The source is open. Signals named before are gone.
    Started {
        source: String,
        rate_hz: u32,
    },
    /// The source was open and went away. It is tried again until it is back,
    /// which [`Heard::Started`] says, or the receiver is dropped.
    Away {
        why: String,
    },
    /// One spectrum line from 0 Hz up. Level 0 is `db_min` and 255 `db_max`.
    Line {
        levels: Vec<u8>,
        hz_per_bin: f32,
        db_min: f32,
        db_max: f32,
    },
    /// Loudest sample since the last one of these, relative to full scale.
    Level {
        peak_db: f32,
        clipped: bool,
    },
    /// A signal is being read. `id` names it from now on.
    Signal {
        id: u32,
        mode: String,
        /// Its middle, in audio hertz.
        center_hz: f64,
        width_hz: f64,
        snr_db: Option<f32>,
        reversed: bool,
    },
    /// An RSID named a mode and its place. It ended at `at_ms`, which is
    /// different for each.
    Announced {
        name: &'static str,
        /// The same in the catalog, or nothing when it is not read here.
        mode: Option<&'static str>,
        center_hz: f64,
        reversed: bool,
        at_ms: i64,
    },
    Text {
        id: u32,
        text: String,
        at_ms: i64,
    },
    /// The signal has been gone for a while.
    Lost {
        id: u32,
    },
    /// A packet, as one line and as it came.
    Packet {
        text: String,
        octets: Vec<u8>,
        duplicate: bool,
        at_ms: i64,
    },
    /// What the packet before this changed about a station, object or item.
    Station(StationNews),
    /// A picture in packets has one packet more. It comes again with each.
    Ssdv {
        /// These two together are its own.
        number: u32,
        started_ms: i64,
        call: String,
        picture: u8,
        width: u16,
        height: u16,
        packets: usize,
        /// Packets that did not come before the last one that did.
        missing: usize,
        /// Its last packet came.
        ended: bool,
        /// The file as base64.
        jpeg: String,
    },
    /// Everything that was read in one period, which may be nothing.
    Period {
        mode: String,
        start_ms: i64,
        width_hz: f64,
        messages: Vec<Message>,
        /// The period was not read, because this computer is too slow.
        left_out: bool,
        /// A first look before it was over. The whole period follows, with
        /// these messages in it under the same names.
        early: bool,
    },
    /// A NAVTEX message, again each time there is more of it.
    Navtex {
        /// The same for all of one message.
        message: u32,
        /// Station, subject, number, and what is wrong with it.
        title: String,
        text: String,
        /// `receiving`, `complete` or `incomplete`.
        state: &'static str,
        /// A clean copy of the same came before.
        repeat: bool,
        started_ms: i64,
    },
    /// A POCSAG page, an ALE call or a frame of telemetry.
    Page {
        mode: &'static str,
        /// The pager or the stations, and what is wrong with it.
        title: String,
        text: String,
        at_ms: i64,
    },
    /// A digital picture's signal is there. About once a second.
    DigitalSignal {
        /// Empty until all of it came.
        call: String,
        /// A, B or E.
        robustness: char,
        /// 2.5 kHz wide, or 2.3 kHz.
        wide: bool,
        points: u8,
        snr_db: f32,
        /// How much too high it is.
        off_hz: f64,
        /// The data of the last part was whole.
        good: bool,
        /// Speech or text, which is not read.
        audio: bool,
    },
    /// More of a file in such a signal came, or it is over.
    DigitalFile {
        /// Names it, until another sender has the same number.
        file: u16,
        /// `file.bin` until its name came.
        name: String,
        parts: usize,
        of: Option<usize>,
        whole: bool,
        /// Nothing more comes.
        over: bool,
        at_ms: i64,
        /// The picture as base64, in a kind that a browser opens.
        image: Option<String>,
        text: Option<String>,
        /// Why a whole file is not shown.
        why: Option<String>,
    },
    /// The digital signal is gone.
    DigitalLost,
    /// A picture begins. `picture` names it.
    Picture {
        picture: u32,
        /// Its format, for people.
        name: String,
        width: usize,
        height: usize,
        /// It began with a header. Otherwise its top is missing.
        header: bool,
        /// How much too high its tones are.
        off_hz: f64,
        started_ms: i64,
    },
    /// More of a picture: rows from `first` on, as red, green and blue in
    /// base64.
    PictureRows {
        picture: u32,
        first: usize,
        rgb: String,
    },
    /// The picture is over. This is all of it once more, put straight.
    PictureDone {
        picture: u32,
        /// Rows that came.
        rows: usize,
        clock_ppm: f64,
        off_hz: f64,
        rgb: String,
    },
    /// Columns of Hell that came in, oldest first. Each has 28 shades from
    /// the bottom to the top, 255 the darkest, in base64.
    Columns {
        shades: String,
        at_ms: i64,
    },
    /// The control signals before a chart are heard.
    ChartWaiting,
    /// A chart begins. `chart` names it.
    Chart {
        chart: u32,
        ioc: u32,
        lpm: u32,
        width: usize,
        /// It began with its phasing. Otherwise its left edge is not known.
        phased: bool,
        clock_ppm: f64,
        /// How much too high its tones are.
        off_hz: f64,
        started_ms: i64,
    },
    /// More of it: rows from `first` on, a byte from black to white for each
    /// point, in base64.
    ChartRows {
        chart: u32,
        first: usize,
        gray: String,
    },
    /// It has so many rows. Any after them were none of it.
    ChartDone {
        chart: u32,
        rows: usize,
        /// `stop`, `next`, `asked` or `too_long`.
        end: &'static str,
    },
    /// A second of a time signal.
    TimeSecond {
        /// `WWV` or `WWVH`, whichever is stronger.
        station: &'static str,
        /// How far the ticks are above the noise.
        tick_db: f64,
        /// The same for the other station, when it is heard too.
        other_db: Option<f64>,
        /// Its number in the minute, once the minute is found.
        second: Option<u8>,
        /// When it began, once the code is read.
        utc_ms: Option<i64>,
        /// The time is counted on, since the code is not clear now.
        held: bool,
        /// How far this computer's clock is ahead, with the delay of the
        /// signal and the sound card.
        ahead_ms: Option<f64>,
        /// UT1 less UTC, in tenths of a second.
        ut1_tenths: Option<i8>,
        /// Daylight saving time in the United States.
        summer: Option<bool>,
        /// A leap second comes at the end of the month.
        leap: Option<bool>,
    },
    /// Speech is coming in. Told a few times a second.
    Voice {
        /// In 3000 Hz.
        snr_db: f32,
        /// How far the signal is too high, in hertz.
        off_hz: f32,
        seconds: f64,
        started_ms: i64,
    },
    /// It is over.
    VoiceOver {
        seconds: f64,
        started_ms: i64,
        /// The sender said so. Otherwise the signal was lost.
        finished: bool,
    },
    /// A signal is about 62.5 Hz too high (1) or too low (-1) to be received,
    /// or no longer (0).
    VoiceOff {
        way: i8,
    },
    /// Speech is played on this output, or not, and why.
    Speaker {
        name: String,
        why: Option<String>,
    },
    /// No ticks of a time signal are heard, or no longer.
    NoTicks,
    /// It was no picture.
    PictureDropped {
        picture: u32,
    },
    /// There was data at the speed of a packet mode for a while, but no packet
    /// could be read in it.
    NoPackets {
        baud: u32,
        at_ms: i64,
    },
    /// The source has too few samples a second for this mode.
    TooSlow {
        rate_hz: u32,
        least_hz: u32,
    },
    /// Audio went missing.
    Gap {
        samples: u64,
    },
    /// The source was retuned or restarted. Halves are not joined.
    Retuned,
    /// Where a receive stream is tuned, when it says so.
    Dial {
        hz: Option<f64>,
    },
    /// What is received is being written to `path`. Told each second.
    Recording {
        path: String,
        seconds: f64,
        /// How much longer there is room for on the disk, when that is less
        /// than the recording may still take.
        room_s: Option<f64>,
    },
    /// The recording is closed, and why when that was not asked for.
    Recorded {
        path: String,
        why: Option<String>,
    },
    /// How far a file was played.
    Playing {
        seconds: f64,
        of: f64,
    },
    /// The file was played to its end.
    Played,
    /// The source is closed, and why when that was not asked for.
    Ended {
        why: Option<String>,
    },
}

pub(crate) fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as i64)
}

enum Reader {
    Psk(Box<PskFinder>),
    Rtty(Box<RttyFinder>),
    /// With whether the tones are upside down.
    Tones(Box<TonesFinder>, bool),
    One(Box<dyn ModeDecoder>),
    Packet(
        Box<PacketDemodulator>,
        packet::Receiver,
        Box<(Stations, Album)>,
    ),
    /// The mode, what to add to this computer's clock, and how hard to look.
    Periods(PeriodMode, i64, Depth, PeriodReader),
    Navtex(Box<NavtexReceiver>),
    Pages(PocsagReceiver),
    Calls(Box<AleReceiver>),
    Telemetry(Box<FuncubeReceiver>),
    Frames(Box<Ax100Receiver>),
    Hades(Box<HadesReceiver>, Box<Album>),
    Pictures(Box<SstvReceiver>),
    Hamdrm(Box<crate::hamdrm::Ear>),
    Time(Box<TimeReceiver>),
    /// With the newest order.
    Fax(Box<FaxReceiver>, u32),
    Voice(Box<VoiceEar>),
    Letters(HellReceiver),
}

/// Hears FreeDV, and plays the speech.
#[derive(Default)]
struct VoiceEar {
    receiver: VoiceReceiver,
    play: Option<(String, Option<RadioOutput>)>,
    speaker: Option<Speaker>,
    /// The output was tried, and could not be used.
    failed: bool,
    /// When the over began, and its samples so far.
    over: Option<(i64, usize)>,
    until_told: usize,
    way: i8,
}

impl VoiceEar {
    fn play_on(&mut self, name: Option<String>, radio: Option<RadioOutput>) {
        let play = name.map(|name| (name, radio));
        if self.play != play {
            self.play = play;
            self.speaker = None;
            self.failed = false;
        }
    }

    /// The output is opened with the first speech.
    fn say(&mut self, speech: &[f32], out: &mut Vec<Heard>) {
        let Some((name, radio)) = self.play.as_ref().filter(|_| !self.failed) else {
            return;
        };
        let mut opened = false;
        let said = match &mut self.speaker {
            Some(speaker) => speaker.say(speech),
            none => Speaker::open(name, radio.as_ref()).and_then(|speaker| {
                opened = true;
                none.insert(speaker).say(speech)
            }),
        };
        self.failed = said.is_err();
        if opened || self.failed {
            let name = name.clone();
            let why = said.err();
            out.push(Heard::Speaker { name, why });
        }
    }

    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        at_ms: i64,
        out: &mut Vec<Heard>,
    ) -> Result<(), ModeError> {
        for event in self.receiver.push(samples, rate)? {
            self.news(event, at_ms, out);
        }
        self.until_told = self.until_told.saturating_sub(samples.len());
        if let (Some((started_ms, said)), Some(signal), 0) =
            (self.over, self.receiver.signal(), self.until_told)
        {
            self.until_told = rate.hz() as usize / 4;
            out.push(Heard::Voice {
                snr_db: signal.snr_db,
                off_hz: signal.off_hz,
                seconds: said as f64 / f64::from(SPEECH_HZ),
                started_ms,
            });
        }
        let way = self.receiver.mistuned().unwrap_or(0);
        if way != self.way {
            self.way = way;
            out.push(Heard::VoiceOff { way });
        }
        Ok(())
    }

    fn news(&mut self, event: VoiceEvent, at_ms: i64, out: &mut Vec<Heard>) {
        match event {
            VoiceEvent::Started => {
                self.over = Some((at_ms, 0));
                self.until_told = 0;
            }
            VoiceEvent::Speech(speech) => {
                if let Some((_, said)) = &mut self.over {
                    *said += speech.len();
                }
                self.say(&speech, out);
            }
            VoiceEvent::Ended { finished } => {
                if let Some((started_ms, said)) = self.over.take() {
                    let seconds = said as f64 / f64::from(SPEECH_HZ);
                    out.push(Heard::VoiceOver {
                        seconds,
                        started_ms,
                        finished,
                    });
                }
            }
        }
    }

    fn reset(&mut self, out: &mut Vec<Heard>) {
        for event in self.receiver.finish() {
            self.news(event, 0, out);
        }
        self.receiver = VoiceReceiver::new();
        if std::mem::take(&mut self.way) != 0 {
            out.push(Heard::VoiceOff { way: 0 });
        }
    }
}

/// How much audio is kept, to go back to the start of a message that was
/// announced.
const KEPT_S: usize = 60;

/// Looks for RSIDs, and keeps what came after them.
#[derive(Default)]
struct Announcements {
    receiver: rsid::Receiver,
    rate: Option<SampleRate>,
    kept: VecDeque<f32>,
    /// The time of each, and the samples since its end.
    since: Vec<(i64, usize)>,
}

impl Announcements {
    /// `samples` ended at `at_ms`.
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        at_ms: i64,
        out: &mut Vec<Heard>,
    ) -> Result<(), ModeError> {
        if self.rate != Some(rate) {
            *self = Self {
                rate: Some(rate),
                ..Self::default()
            };
        }
        let most = KEPT_S * rate.hz() as usize;
        self.kept.extend(samples);
        let over = self.kept.len().saturating_sub(most);
        self.kept.drain(..over);
        for (_, ago) in &mut self.since {
            *ago += samples.len();
        }
        self.since.retain(|(_, ago)| *ago <= most);
        let mut found = Vec::new();
        self.receiver.push(samples, rate, &mut found)?;
        for heard in found {
            let mut end_ms = at_ms - ms_of(heard.ago, rate);
            while self.since.iter().any(|(ms, _)| *ms == end_ms) {
                end_ms += 1;
            }
            self.since.push((end_ms, heard.ago));
            out.push(Heard::Announced {
                name: heard.named.name,
                mode: heard.named.mode,
                center_hz: heard.centre_hz,
                reversed: heard.reversed,
                at_ms: end_ms,
            });
        }
        Ok(())
    }

    /// What came after the one of `at_ms`.
    fn after(&self, at_ms: i64) -> Option<(Vec<f32>, SampleRate)> {
        let (_, ago) = self.since.iter().find(|(ms, _)| *ms == at_ms)?;
        let first = self.kept.len().checked_sub(*ago)?;
        Some((self.kept.range(first..).copied().collect(), self.rate?))
    }
}

fn ms_of(samples: usize, rate: SampleRate) -> i64 {
    (samples as u64 * 1_000 / u64::from(rate.hz())) as i64
}

/// Turns audio into spectrum lines and text.
pub struct Ear {
    reader: Reader,
    /// What the test signals are to be.
    test: String,
    spectrum: Option<Lines>,
    /// How far up the lines go.
    top_hz: f32,
    /// How close they look.
    detail: Detail,
    peak: f32,
    /// What the decoders hear is this much louder than what came in.
    gain: f32,
    until_level: usize,
    /// It was said that this rate is too low for the mode.
    too_slow: Option<SampleRate>,
    /// Messages so far, and those of the last period.
    messages: u32,
    marked: std::ops::Range<u32>,
    /// The start of the period that was read early, and its messages.
    early: (i64, Vec<Message>),
    out: Vec<Heard>,
    announced: Announcements,
    /// When the newest audio ended.
    at_ms: i64,
    /// From now to the time the audio was heard, for a file.
    shift_ms: i64,
}

impl Ear {
    /// # Errors
    ///
    /// The mode has no decoder in this program.
    pub fn new(reading: &Reading) -> Result<Self, String> {
        let mut out = Vec::new();
        Ok(Self {
            reader: reader(reading, &mut out)?,
            test: test_mode(reading),
            spectrum: None,
            top_hz: shown_of(reading),
            detail: Detail::Usual,
            peak: 0.0,
            gain: 1.0,
            until_level: 0,
            too_slow: None,
            messages: 1,
            marked: 0..0,
            early: (0, Vec::new()),
            out,
            announced: Announcements::default(),
            at_ms: 0,
            shift_ms: 0,
        })
    }

    /// Read something else from now on.
    ///
    /// # Errors
    ///
    /// The mode has no decoder. The one in use stays.
    pub fn change(&mut self, reading: &Reading) -> Result<(), String> {
        if let (
            Reader::Periods(ft, clock, looks, periods),
            Reading::Periods {
                mode,
                depth,
                clock_ms,
                focus_hz,
                top_hz,
                expect,
            },
        ) = (&mut self.reader, reading)
        {
            // Another place is no reason to lose the period that runs.
            if ft.id() == mode && clock == clock_ms && Depth::named(depth) == Some(*looks) {
                self.top_hz = top_of(*top_hz)?;
                periods.set_focus(*focus_hz);
                periods.expect(expect.clone());
                periods.set_top(top_hz.unwrap_or(0.0));
                return Ok(());
            }
        }
        if let (Reader::Fax(fax, last), Reading::Fax { order, start }) = (&mut self.reader, reading)
        {
            let mut events = Vec::new();
            if std::mem::replace(last, *order) != *order {
                match start {
                    Some(FaxStart { ioc, lpm }) => {
                        let density = Density::of(*ioc).ok_or("no such index of cooperation")?;
                        if !fax.start(density, *lpm, &mut events) {
                            return Err("a chart cannot be started before audio arrives".into());
                        }
                    }
                    None => fax.stop(&mut events),
                }
            }
            let at_ms = now_ms() + self.shift_ms;
            let news = events.into_iter().map(|event| chart_news(event, at_ms));
            self.out.extend(news);
            return Ok(());
        }
        if let (Reader::Voice(voice), Reading::Voice { speaker, radio }) =
            (&mut self.reader, reading)
        {
            // Another output is no reason to lose the over that runs.
            voice.play_on(speaker.clone(), radio.clone());
            return Ok(());
        }
        if let (Reader::Letters(letters), Reading::Letters { center_hz, mode }) =
            (&mut self.reader, reading)
        {
            // Tuning goes on in the same column.
            let config = hell_at(mode, *center_hz)?;
            letters.tune(config);
            self.test = test_mode(reading);
            self.out.push(letters_signal(config));
            return Ok(());
        }
        let mut first = Vec::new();
        let reader = reader(reading, &mut first)?;
        self.start_over();
        if matches!(self.reader, Reader::One(_) | Reader::Navtex(_)) {
            self.out.push(Heard::Lost { id: 0 });
        }
        let marked = std::mem::take(&mut self.marked);
        self.out.extend(marked.map(|id| Heard::Lost { id }));
        self.reader = reader;
        self.too_slow = None;
        self.test = test_mode(reading);
        self.top_hz = shown_of(reading);
        self.out.extend(first);
        if let Reading::One {
            since_ms: Some(since_ms),
            ..
        } = reading
        {
            self.replay(*since_ms).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Read what came after an announcement again, as if it came now.
    fn replay(&mut self, since_ms: i64) -> Result<(), ModeError> {
        let Some((samples, rate)) = self.announced.after(since_ms) else {
            return Ok(());
        };
        let mut left = samples.len();
        for part in samples.chunks(rate.hz() as usize / 10) {
            left -= part.len();
            self.read(part, rate, self.at_ms - ms_of(left, rate))?;
        }
        Ok(())
    }

    /// Read `samples`. Collect the result with [`take`](Self::take).
    ///
    /// # Errors
    ///
    /// The rate does not suit the mode.
    pub fn push(&mut self, samples: &[f32], rate: SampleRate) -> Result<(), ModeError> {
        self.push_at(samples, rate, now_ms() + self.shift_ms)
    }

    /// `samples` ended at `at_ms`.
    fn push_at(&mut self, samples: &[f32], rate: SampleRate, at_ms: i64) -> Result<(), ModeError> {
        // The level is that of the input: a gain here cannot undo clipping.
        self.look(samples, rate);
        self.at_ms = at_ms;
        (self.announced).push(samples, rate, at_ms, &mut self.out)?;
        self.read(samples, rate, at_ms)
    }

    fn read(&mut self, samples: &[f32], rate: SampleRate, at_ms: i64) -> Result<(), ModeError> {
        let louder: Vec<f32>;
        let samples = if self.gain == 1.0 {
            samples
        } else {
            louder = samples.iter().map(|s| s * self.gain).collect();
            &louder
        };
        let out = &mut self.out;
        match &mut self.reader {
            Reader::Psk(finder) => {
                let mut found = Vec::new();
                finder.push(samples, rate, &mut found)?;
                out.extend(found.into_iter().map(|f| news(f, at_ms, psk_signal)));
            }
            Reader::Rtty(finder) => {
                let mut found = Vec::new();
                finder.push(samples, rate, &mut found)?;
                out.extend(found.into_iter().map(|f| news(f, at_ms, rtty_signal)));
            }
            Reader::Tones(finder, reverse) => {
                let (mut found, tell) = (Vec::new(), tones_signal(*reverse));
                finder.push(samples, rate, &mut found)?;
                out.extend(found.into_iter().map(|f| news(f, at_ms, tell)));
            }
            Reader::One(decoder) => {
                let mut events = Vec::new();
                decoder.push_samples(samples, rate, &mut events)?;
                let text: String = events.into_iter().map(|e| e.text).collect();
                if !text.is_empty() {
                    out.push(Heard::Text { id: 0, text, at_ms });
                }
            }
            Reader::Letters(letters) => {
                let mut columns = Vec::new();
                letters.push(samples, rate, &mut columns)?;
                if !columns.is_empty() {
                    let shades = base64::encode(&columns.concat());
                    out.push(Heard::Columns { shades, at_ms });
                }
            }
            Reader::Packet(audio, ..) if rate.hz() < audio.speed().least_rate_hz() => {
                // Another mode or source may be chosen, so this is no fault.
                if self.too_slow != Some(rate) {
                    self.too_slow = Some(rate);
                    out.push(Heard::TooSlow {
                        rate_hz: rate.hz(),
                        least_hz: audio.speed().least_rate_hz(),
                    });
                }
            }
            Reader::Packet(audio, frames, known) => {
                let (heard, album) = &mut **known;
                for octets in audio.push(samples, rate)? {
                    // In the information of a frame, or in the place of one.
                    for packet in ssdv::packets(&octets) {
                        let changed = album.add(packet, at_ms);
                        out.extend(changed.map(|(number, picture)| ssdv_news(number, picture)));
                    }
                    let (text, duplicate, news) = match frames.frame(0, &octets, at_ms) {
                        Ok(report) => (
                            describe(&report),
                            report.duplicate,
                            stations::news(heard, &report),
                        ),
                        Err(bad) => (format!("unreadable frame: {}", bad.error), false, None),
                    };
                    out.push(Heard::Packet {
                        text,
                        octets,
                        duplicate,
                        at_ms,
                    });
                    out.extend(news.map(Heard::Station));
                }
                if audio.take_foreign() {
                    let baud = audio.speed().baud() as u32;
                    out.push(Heard::NoPackets { baud, at_ms });
                }
            }
            Reader::Navtex(navtex) => {
                let mut messages = Vec::new();
                navtex.push(samples, rate, at_ms, &mut messages)?;
                out.extend(messages.into_iter().map(navtex_message));
            }
            Reader::Pages(pocsag) => {
                let mut pages = Vec::new();
                pocsag.push(samples, rate, &mut pages)?;
                out.extend(pages.iter().map(|page| page_of(page, at_ms)));
            }
            Reader::Telemetry(funcube) => {
                let mut frames = Vec::new();
                funcube.push(samples, rate, &mut frames)?;
                for frame in &frames {
                    let reports = funcube.reports(frame).into_iter();
                    out.extend(reports.map(|report| report_of(report, at_ms)));
                }
            }
            Reader::Frames(ax100) => {
                let mut frames = Vec::new();
                ax100.push(samples, rate, &mut frames)?;
                out.extend(frames.iter().map(|frame| frame_of(frame, at_ms)));
            }
            Reader::Hades(hades, album) => {
                let mut frames = Vec::new();
                hades.push(samples, rate, &mut frames)?;
                for frame in &frames {
                    out.push(packet_of(frame, at_ms));
                    let changed = frame.picture().and_then(|part| album.add(part, at_ms));
                    out.extend(changed.map(|(number, picture)| ssdv_news(number, picture)));
                }
            }
            Reader::Calls(ale) => {
                let mut calls = Vec::new();
                ale.push(samples, rate, &mut calls)?;
                out.extend(calls.iter().map(|call| call_of(call, at_ms)));
            }
            Reader::Hamdrm(ear) => ear.push(samples, rate, at_ms, out)?,
            Reader::Pictures(sstv) => {
                let mut events = Vec::new();
                sstv.push(samples, rate, &mut events)?;
                out.extend(events.into_iter().map(|event| picture_news(event, at_ms)));
            }
            Reader::Fax(fax, _) => {
                let mut events = Vec::new();
                fax.push(samples, rate, &mut events)?;
                out.extend(events.into_iter().map(|event| chart_news(event, at_ms)));
            }
            Reader::Voice(voice) => voice.push(samples, rate, at_ms, out)?,
            Reader::Time(time) => {
                let mut events = Vec::new();
                time.push(samples, rate, &mut events)?;
                out.extend(events.into_iter().map(|event| time_news(event, at_ms)));
            }
            Reader::Periods(mode, clock_ms, _, periods) => {
                periods.push(samples, rate, at_ms + *clock_ms);
                for read in periods.take() {
                    let left_out = read.found.is_none();
                    let mut told = match std::mem::take(&mut self.early) {
                        (start_ms, told) if start_ms == read.start_ms => told,
                        _ => Vec::new(),
                    };
                    let first = told.first().map_or(self.messages, |m| m.id);
                    let mut messages = Vec::new();
                    for decode in read.found.unwrap_or_default() {
                        let known = told.iter().position(|m| {
                            m.text == decode.text
                                && (m.freq_hz - decode.freq_hz).abs() < SAME_PLACE_HZ
                        });
                        let id = known.map_or(self.messages, |at| told.remove(at).id);
                        self.messages += u32::from(known.is_none());
                        messages.push(Message {
                            id,
                            text: decode.text,
                            snr_db: decode.snr_db,
                            dt_s: decode.dt_s,
                            freq_hz: decode.freq_hz,
                            drift_hz: decode.drift_hz,
                            quality: decode.quality,
                            early: read.early || known.is_some(),
                            subtracted: decode.subtracted,
                            guessed: decode.guessed,
                            focused: decode.focused,
                            assumed: decode.assumed,
                            combined: decode.combined,
                        });
                    }
                    // What was told stays told.
                    messages.append(&mut told);
                    self.marked = first..self.messages;
                    if read.early {
                        self.early = (read.start_ms, messages.clone());
                    }
                    out.push(Heard::Period {
                        mode: mode.id().into(),
                        start_ms: read.start_ms,
                        width_hz: mode.width_hz(),
                        messages,
                        left_out,
                        early: read.early,
                    });
                }
            }
        }
        Ok(())
    }

    /// Start over after a retune or a gap.
    pub fn reset(&mut self) {
        self.announced = Announcements::default();
        self.start_over();
    }

    fn start_over(&mut self) {
        let (out, at_ms) = (&mut self.out, now_ms() + self.shift_ms);
        match &mut self.reader {
            Reader::Psk(finder) => {
                let mut found = Vec::new();
                finder.reset(&mut found);
                out.extend(found.into_iter().map(|f| news(f, at_ms, psk_signal)));
            }
            Reader::Rtty(finder) => {
                let mut found = Vec::new();
                finder.reset(&mut found);
                out.extend(found.into_iter().map(|f| news(f, at_ms, rtty_signal)));
            }
            Reader::Tones(finder, reverse) => {
                let (mut found, tell) = (Vec::new(), tones_signal(*reverse));
                finder.reset(&mut found);
                out.extend(found.into_iter().map(|f| news(f, at_ms, tell)));
            }
            Reader::One(decoder) => decoder.reset(),
            Reader::Letters(letters) => letters.reset(),
            Reader::Packet(audio, ..) => audio.reset(),
            Reader::Periods(.., periods) => periods.reset(),
            Reader::Navtex(navtex) => {
                let mut messages = Vec::new();
                navtex.reset(at_ms, &mut messages);
                out.extend(messages.into_iter().map(navtex_message));
            }
            Reader::Pages(pocsag) => {
                let mut pages = Vec::new();
                pocsag.reset(&mut pages);
                out.extend(pages.iter().map(|page| page_of(page, at_ms)));
            }
            Reader::Calls(ale) => {
                let mut calls = Vec::new();
                ale.reset(&mut calls);
                out.extend(calls.iter().map(|call| call_of(call, at_ms)));
            }
            Reader::Telemetry(funcube) => funcube.reset(),
            Reader::Frames(ax100) => ax100.reset(),
            Reader::Hades(hades, _) => hades.reset(),
            Reader::Time(time) => time.reset(),
            Reader::Voice(voice) => voice.reset(out),
            Reader::Fax(fax, _) => {
                let mut events = Vec::new();
                fax.reset(&mut events);
                out.extend(events.into_iter().map(|event| chart_news(event, at_ms)));
            }
            Reader::Hamdrm(ear) => ear.reset(at_ms, out),
            Reader::Pictures(sstv) => {
                let mut events = Vec::new();
                sstv.reset(&mut events);
                out.extend(events.into_iter().map(|event| picture_news(event, at_ms)));
            }
        }
        self.spectrum = None;
    }

    /// What there is to say since the last call.
    pub fn take(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.out)
    }

    fn look(&mut self, samples: &[f32], rate: SampleRate) {
        for &sample in samples {
            self.peak = self.peak.max(sample.abs());
        }
        self.until_level = self.until_level.saturating_sub(samples.len());
        if self.until_level == 0 {
            self.out.push(Heard::Level {
                peak_db: 20.0 * self.peak.max(1.0e-6).log10(),
                clipped: self.peak >= 0.999,
            });
            self.peak = 0.0;
            self.until_level = rate.hz() as usize / 4;
        }
        if self.spectrum.as_ref().is_none_or(|lines| {
            (lines.rate, lines.top_hz, lines.detail) != (rate, self.top_hz, self.detail)
        }) {
            self.spectrum = Lines::new(rate, self.top_hz, self.detail);
        }
        if let Some(lines) = &mut self.spectrum {
            lines.push(samples, &mut self.out);
        }
    }
}

/// How far up to show a receiver that is read to `hz`.
fn top_of(hz: Option<f64>) -> Result<f32, String> {
    match hz {
        Some(hz) if !(1_000.0..=WIDEST_HZ).contains(&hz) => Err(format!(
            "look up to a place between 1000 and {WIDEST_HZ} Hz"
        )),
        hz => Ok(TOP_HZ.max(hz.unwrap_or(0.0) as f32)),
    }
}

/// The same for anything that is read. Only the periods can be wide.
fn shown_of(reading: &Reading) -> f32 {
    match reading {
        Reading::Periods { top_hz, .. } => top_of(*top_hz).unwrap_or(TOP_HZ),
        _ => TOP_HZ,
    }
}

/// What the lines tell apart. A longer look tells closer frequencies apart
/// and blurs what changes fast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// About 12 Hz, from a twelfth of a second.
    Time,
    /// About 3 Hz, from a third of a second.
    #[default]
    Usual,
    /// Under 1 Hz, from more than a second.
    Frequency,
}

impl Detail {
    fn from_number(n: u32) -> Self {
        [Self::Time, Self::Usual, Self::Frequency]
            .into_iter()
            .find(|d| *d as u32 == n)
            .unwrap_or_default()
    }
}

/// The spectrum of the last few tenths of a second, several times a second.
struct Lines {
    rate: SampleRate,
    top_hz: f32,
    detail: Detail,
    plan: Spectrum,
    window: Vec<f32>,
    fresh: usize,
    power: Vec<f32>,
    db: Vec<f32>,
    floor_db: Option<f32>,
}

impl Lines {
    fn new(rate: SampleRate, top_hz: f32, detail: Detail) -> Option<Self> {
        // About 3 Hz a bin, enough to tell two PSK31 signals apart.
        let usual = (rate.hz() as usize / 4).next_power_of_two();
        let len = match detail {
            Detail::Time => usual / 4,
            Detail::Usual => usual,
            Detail::Frequency => usual * 4,
        };
        let plan = Spectrum::new(len).ok()?;
        let bins = plan.bin_count();
        let shown = (top_hz * len as f32 / rate.hz() as f32) as usize;
        Some(Self {
            rate,
            top_hz,
            detail,
            plan,
            window: Vec::with_capacity(2 * len),
            fresh: 0,
            power: vec![0.0; bins],
            db: vec![0.0; shown.min(bins)],
            floor_db: None,
        })
    }

    fn push(&mut self, samples: &[f32], out: &mut Vec<Heard>) {
        let len = 2 * self.power.len();
        let hop = (self.rate.hz() / LINES) as usize;
        for part in samples.chunks(hop / 2) {
            self.window.extend_from_slice(part);
            self.fresh += part.len();
            if self.window.len() > len {
                self.window.drain(..self.window.len() - len);
            }
            if self.window.len() < len || self.fresh < hop {
                continue;
            }
            self.fresh = 0;
            if self.plan.power(&self.window, &mut self.power).is_err() {
                continue;
            }
            power_db(&self.power, &mut self.db);
            let mut sorted = self.db.clone();
            let middle = sorted.len() / 2;
            let now = *sorted.select_nth_unstable_by(middle, f32::total_cmp).1;
            // Slow enough that one loud signal does not darken the rest.
            // Silence is no noise floor. Most radios mute while they transmit,
            // and the lines before and after have to keep their colors.
            if now > SILENT_DB {
                self.floor_db = Some(self.floor_db.map_or(now, |old| old + 0.1 * (now - old)));
            }
            let floor = self.floor_db.unwrap_or(FIRST_FLOOR_DB);
            let (db_min, db_max) = (floor - BELOW_FLOOR_DB, floor + ABOVE_FLOOR_DB);
            let mut levels = vec![0; self.db.len()];
            quantize_db(&self.db, db_min, db_max, &mut levels);
            out.push(Heard::Line {
                levels,
                hz_per_bin: self.rate.hz() as f32 / len as f32,
                db_min,
                db_max,
            });
        }
    }
}

fn reader(reading: &Reading, out: &mut Vec<Heard>) -> Result<Reader, String> {
    Ok(match reading {
        Reading::FindPsk => Reader::Psk(Box::default()),
        Reading::FindRtty => Reader::Rtty(Box::default()),
        Reading::FindTones { reverse } => {
            Reader::Tones(Box::new(TonesFinder::new(*reverse)), *reverse)
        }
        Reading::Letters { center_hz, mode } => {
            let config = hell_at(mode, *center_hz)?;
            out.push(letters_signal(config));
            Reader::Letters(HellReceiver::new(config))
        }
        Reading::Pages => Reader::Pages(PocsagReceiver::new()),
        Reading::Calls => Reader::Calls(Box::default()),
        Reading::Telemetry => Reader::Telemetry(Box::default()),
        Reading::Frames => Reader::Frames(Box::default()),
        Reading::Hades => Reader::Hades(Box::default(), Box::default()),
        Reading::Pictures => Reader::Pictures(Box::default()),
        Reading::Hamdrm => Reader::Hamdrm(Box::default()),
        Reading::Time { .. } => Reader::Time(Box::default()),
        Reading::Fax { order, .. } => Reader::Fax(Box::default(), *order),
        Reading::Voice { speaker, radio } => {
            let mut voice = VoiceEar::default();
            voice.play_on(speaker.clone(), radio.clone());
            Reader::Voice(Box::new(voice))
        }
        Reading::Packet { mode, center_hz } => {
            let speed = packet_speed(mode).ok_or_else(|| format!("{mode} is not a packet mode"))?;
            let mut audio = PacketDemodulator::new(speed);
            if let Some(center_hz) = *center_hz {
                if !(200.0..=3_900.0).contains(&center_hz) {
                    return Err("the signal is outside the audio".into());
                }
                audio = audio.at(center_hz);
            }
            Reader::Packet(Box::new(audio), packet::Receiver::new(), Box::default())
        }
        Reading::Periods {
            mode,
            depth,
            clock_ms,
            focus_hz,
            top_hz,
            expect,
        } => {
            let ft = PeriodMode::named(mode).ok_or_else(|| format!("{mode} has no periods"))?;
            let depth = Depth::named(depth).ok_or("the depth is fast, normal or deep")?;
            if clock_ms.abs() > MAX_CLOCK_MS {
                return Err("the clock is too far off. Set it in the system".into());
            }
            let mut periods = PeriodReader::new(ft, depth, true);
            periods.set_early(true);
            periods.set_focus(*focus_hz);
            periods.expect(expect.clone());
            top_of(*top_hz)?;
            periods.set_top(top_hz.unwrap_or(0.0));
            Reader::Periods(ft, *clock_ms, depth, periods)
        }
        Reading::Broadcast {
            mode,
            center_hz,
            reverse,
        } => {
            let mut config = SitorConfig::default();
            config.centre_hz = center_hz.unwrap_or(config.centre_hz);
            config.reverse = *reverse;
            if !(200.0..=3_800.0).contains(&config.centre_hz) {
                return Err("choose a place between 200 and 3800 Hz".into());
            }
            let reader = match mode.as_str() {
                "navtex" => Reader::Navtex(Box::new(NavtexReceiver::new(config))),
                "sitor-b" => Reader::One(Box::new(SitorDecoder::new(config))),
                _ => return Err(format!("{mode} is not a broadcast mode")),
            };
            out.push(broadcast(mode, &config));
            reader
        }
        Reading::One {
            mode,
            center_hz,
            shift_hz,
            reverse,
            since_ms: _,
        } => {
            let signal = Keyboard::new(mode, *center_hz, *shift_hz, *reverse)?;
            Reader::One(match signal {
                Keyboard::Rtty(config) => {
                    out.push(rtty_signal(0, &config));
                    Box::new(RttyDecoder::new(config))
                }
                Keyboard::Psk(config) => {
                    out.push(psk_at(0, &config, None));
                    Box::new(PskDecoder::new(config))
                }
                Keyboard::Tones(config) => {
                    let TonesConfig {
                        mode, centre_hz, ..
                    } = config;
                    let place = TonesSignal { mode, centre_hz };
                    out.push(tones_signal(config.reverse)(0, &place));
                    Box::new(TonesDecoder::new(config))
                }
                Keyboard::Hell(_) => return Err("Feld-Hell is read by eye".into()),
            })
        }
    })
}

fn broadcast(mode: &str, config: &SitorConfig) -> Heard {
    Heard::Signal {
        id: 0,
        mode: mode.into(),
        center_hz: config.centre_hz,
        width_hz: SitorConfig::WIDTH_HZ,
        snr_db: None,
        reversed: config.reverse,
    }
}

fn ssdv_news(number: u32, picture: &ssdv::Picture) -> Heard {
    let (width, height) = picture.size();
    Heard::Ssdv {
        number,
        started_ms: picture.started_ms(),
        call: picture.call().into(),
        picture: picture.number(),
        width,
        height,
        packets: picture.heard(),
        missing: picture.missing(),
        ended: picture.ended(),
        jpeg: base64::encode(&picture.jpeg()),
    }
}

fn page_of(page: &pocsag::Page, at_ms: i64) -> Heard {
    Heard::Page {
        mode: "pocsag",
        title: page.title(),
        text: page.text(),
        at_ms,
    }
}

fn report_of(report: Report, at_ms: i64) -> Heard {
    Heard::Page {
        mode: "funcube",
        title: report.title,
        text: report.text,
        at_ms,
    }
}

fn frame_of(frame: &ax100::Frame, at_ms: i64) -> Heard {
    Heard::Page {
        mode: "ax100",
        title: frame.title(),
        text: frame.text(),
        at_ms,
    }
}

fn packet_of(frame: &hades::Frame, at_ms: i64) -> Heard {
    Heard::Page {
        mode: "hades",
        title: frame.title(),
        text: frame.text(),
        at_ms,
    }
}

fn call_of(call: &Call, at_ms: i64) -> Heard {
    Heard::Page {
        mode: "ale-2g",
        title: call.title(),
        text: call.text(),
        at_ms,
    }
}

fn chart_news(event: FaxEvent, at_ms: i64) -> Heard {
    match event {
        FaxEvent::Waiting => Heard::ChartWaiting,
        FaxEvent::Started {
            id,
            density,
            lpm,
            phased,
            clock_ppm,
            off_hz,
            ago_s,
        } => Heard::Chart {
            chart: id,
            ioc: density.ioc(),
            lpm,
            width: density.width(),
            phased,
            clock_ppm,
            off_hz,
            started_ms: at_ms - (1_000.0 * ago_s) as i64,
        },
        FaxEvent::Rows { id, first, gray } => Heard::ChartRows {
            chart: id,
            first,
            gray: base64::encode(&gray),
        },
        FaxEvent::Done { id, rows, end } => Heard::ChartDone {
            chart: id,
            rows,
            end: match end {
                End::Stop => "stop",
                End::Next => "next",
                End::Asked => "asked",
                End::TooLong => "too_long",
            },
        },
    }
}

fn time_news(event: TimeEvent, at_ms: i64) -> Heard {
    let TimeEvent::Second(Second {
        station,
        tick_db,
        other_db,
        lock,
        notes,
        ago_s,
    }) = event
    else {
        return Heard::NoTicks;
    };
    let (utc_ms, held) = match lock {
        Lock::Time { utc_ms, held } => (Some(utc_ms), held),
        _ => (None, false),
    };
    Heard::TimeSecond {
        station: station.name(),
        tick_db,
        other_db,
        second: match lock {
            Lock::Seconds => None,
            Lock::Minute { second } => Some(second),
            Lock::Time { utc_ms, .. } => Some((utc_ms / 1_000).rem_euclid(60) as u8),
        },
        utc_ms,
        held,
        ahead_ms: utc_ms.map(|utc| (at_ms - utc) as f64 - 1_000.0 * ago_s),
        ut1_tenths: notes.map(|n| n.ut1_tenths),
        summer: notes.map(|n| n.summer),
        leap: notes.map(|n| n.leap),
    }
}

fn picture_news(event: PictureEvent, at_ms: i64) -> Heard {
    match event {
        PictureEvent::Started {
            id,
            mode,
            header,
            off_hz,
            ago_s,
        } => Heard::Picture {
            picture: id,
            name: mode.name().into(),
            width: mode.size().0,
            height: mode.size().1,
            header,
            off_hz,
            started_ms: at_ms - (1_000.0 * ago_s) as i64,
        },
        PictureEvent::Rows { id, first, rgb } => Heard::PictureRows {
            picture: id,
            first,
            rgb: base64::encode(&rgb),
        },
        PictureEvent::Done {
            id,
            picture,
            rows,
            clock_ppm,
            off_hz,
        } => Heard::PictureDone {
            picture: id,
            rows,
            clock_ppm,
            off_hz,
            rgb: base64::encode(&picture.rgb),
        },
        PictureEvent::Dropped { id } => Heard::PictureDropped { picture: id },
    }
}

fn navtex_message(message: navtex::Message) -> Heard {
    Heard::Navtex {
        message: message.id,
        title: message.title(),
        state: match message.state {
            navtex::State::Receiving => "receiving",
            navtex::State::Complete => "complete",
            navtex::State::Incomplete => "incomplete",
        },
        repeat: message.repeat,
        started_ms: message.started_ms,
        text: message.text,
    }
}

/// A keyboard mode and where its signal is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Keyboard {
    Rtty(RttyConfig),
    Psk(PskConfig),
    Tones(TonesConfig),
    /// Only sent this way.
    Hell(HellConfig),
}

impl Keyboard {
    /// The middle of the signal.
    pub(crate) fn center_hz(&self) -> f64 {
        match self {
            Self::Rtty(config) => config.centre_hz,
            Self::Psk(config) => config.centre_hz,
            Self::Tones(config) => config.centre_hz,
            Self::Hell(config) => config.centre_hz,
        }
    }

    pub(crate) fn new(
        mode: &str,
        center_hz: Option<f64>,
        shift_hz: Option<f64>,
        reverse: bool,
    ) -> Result<Self, String> {
        let known = |hz: &f64| (100.0..=3_900.0).contains(hz);
        if center_hz.iter().chain(&shift_hz).any(|hz| !known(hz)) {
            return Err("choose a place between 100 and 3900 Hz".into());
        }
        if let Some(speed) = rtty_speed(mode) {
            let mut config = RttyConfig::new(speed);
            config.centre_hz = center_hz.unwrap_or(config.centre_hz);
            config.shift_hz = shift_hz.unwrap_or(config.shift_hz);
            config.reverse = reverse;
            Ok(Self::Rtty(config))
        } else if let Some(mut config) = psk_config(mode) {
            config.centre_hz = center_hz.unwrap_or(config.centre_hz);
            config.reverse = reverse;
            Ok(Self::Psk(config))
        } else if HellKind::named(mode).is_some() {
            let centre_hz = center_hz.unwrap_or(HellConfig::default().centre_hz);
            Ok(Self::Hell(hell_at(mode, centre_hz)?))
        } else if let Some(mut config) = tones_config(mode) {
            config.centre_hz = center_hz.unwrap_or(config.centre_hz);
            config.reverse = reverse;
            Ok(Self::Tones(config))
        } else {
            Err(format!("{mode} is not one of the keyboard modes"))
        }
    }
}

fn news<C>(found: Found<C>, at_ms: i64, signal: impl Fn(u32, &C) -> Heard) -> Heard {
    match found {
        Found::Signal { id, config } => signal(id, &config),
        Found::Text { id, text } => Heard::Text { id, text, at_ms },
        Found::Lost { id } => Heard::Lost { id },
    }
}

fn rtty_signal(id: u32, config: &RttyConfig) -> Heard {
    Heard::Signal {
        id,
        mode: config.speed.id().into(),
        center_hz: config.centre_hz,
        width_hz: config.shift_hz + config.speed.baud(),
        snr_db: None,
        reversed: config.reverse,
    }
}

fn feld_hell() -> String {
    HellKind::Feld.id().into()
}

fn hell_at(mode: &str, centre_hz: f64) -> Result<HellConfig, String> {
    let kind = HellKind::named(mode).ok_or_else(|| format!("{mode} is not a kind of Hell"))?;
    if (200.0..=3_800.0).contains(&centre_hz) {
        Ok(HellConfig { kind, centre_hz })
    } else {
        Err("choose a place between 200 and 3800 Hz".into())
    }
}

fn letters_signal(config: HellConfig) -> Heard {
    Heard::Signal {
        id: 0,
        mode: config.kind.id().into(),
        center_hz: config.centre_hz,
        width_hz: config.kind.width_hz(),
        snr_db: None,
        reversed: false,
    }
}

fn tones_signal(reversed: bool) -> impl Fn(u32, &TonesSignal) -> Heard + Copy {
    move |id, signal| Heard::Signal {
        id,
        mode: signal.mode.id.into(),
        center_hz: signal.centre_hz,
        width_hz: signal.mode.width_hz(),
        snr_db: None,
        reversed,
    }
}

fn psk_signal(id: u32, signal: &fathomdigital_modes::psk_find::PskSignal) -> Heard {
    psk_at(id, &signal.config, Some(signal.snr_db))
}

fn psk_at(id: u32, config: &PskConfig, snr_db: Option<f32>) -> Heard {
    Heard::Signal {
        id,
        mode: config.id().into(),
        center_hz: config.centre_hz,
        width_hz: 2.0 * config.speed.baud(),
        snr_db,
        reversed: config.reverse,
    }
}

/// How a recording is put on the list that the apps share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    /// The folder of the list.
    pub library: PathBuf,
    /// The dial when it began.
    pub freq_hz: Option<u64>,
    /// The mode that was read then. Empty for a search.
    pub mode: String,
}

impl Listing {
    /// Put every file of a finished recording on the list. One that cannot be
    /// listed is still made.
    fn add(&self, files: Vec<(PathBuf, i64, f64)>) {
        for (file, start_ms, seconds) in files.into_iter().filter(|f| f.2 > 0.0) {
            let entry = fathom_recordings::Recording {
                from: "FathomDigital".into(),
                start_ms,
                seconds,
                freq_hz: self.freq_hz,
                mode: self.mode.clone(),
                ..fathom_recordings::Recording::new(&file, fathom_recordings::Kind::Audio)
            };
            if let Err(e) = fathom_recordings::add(&self.library, &entry) {
                eprintln!("the shared list of recordings: {e}");
            }
        }
    }
}

/// What the operator wants recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tape {
    Start {
        path: PathBuf,
        longest: Duration,
        list: Option<Listing>,
    },
    Stop,
}

/// Longest recording that can be asked for.
pub const LONGEST_RECORDING: Duration = Duration::from_secs(24 * 3_600);

/// The most the input can be made louder or quieter, in decibels.
pub const MAX_GAIN_DB: f32 = 40.0;

/// A source being received, until it is dropped.
pub struct Receiver {
    stop: Arc<AtomicBool>,
    wanted: Arc<Mutex<Option<Reading>>>,
    tape: Arc<Mutex<Option<Tape>>>,
    gain: Arc<AtomicU32>,
    detail: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

/// Audio that waits while a finder looks closely at a new signal. On a busy
/// computer that can take a second (see the `load` example).
const HELD_MS: u32 = 4_000;
/// The same for the station's stream, in its blocks.
const HELD_BLOCKS: usize = 256;

impl Receiver {
    /// Open `source` and pass what is heard to `sink`, ending with
    /// [`Heard::Ended`].
    ///
    /// # Errors
    ///
    /// The mode has no decoder. Faults of the source come through `sink`.
    pub fn start(
        source: Source,
        reading: &Reading,
        mut sink: impl FnMut(Heard) + Send + 'static,
    ) -> Result<Self, String> {
        let mut ear = Ear::new(reading)?;
        let stop = Arc::new(AtomicBool::new(false));
        let wanted = Arc::new(Mutex::new(None));
        let tape = Arc::new(Mutex::new(None));
        let gain = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
        let detail = Arc::new(AtomicU32::new(Detail::default() as u32));
        let mut run = Run {
            stop: Arc::clone(&stop),
            wanted: Arc::clone(&wanted),
            tape: Arc::clone(&tape),
            gain: Arc::clone(&gain),
            detail: Arc::clone(&detail),
            recorder: None,
            opened: false,
            away: false,
        };
        let thread = thread::spawn(move || {
            let live = matches!(
                source,
                Source::Device { .. } | Source::Stream { .. } | Source::Named { .. }
            );
            let open = |run: &mut Run, ear: &mut Ear, sink: Sink<'_>| match &source {
                Source::Device { name } => run.device(name.as_deref(), ear, sink),
                Source::Stream { addr } => run.stream(*addr, ear, sink),
                Source::Named { name } => named(name).and_then(|addr| run.stream(addr, ear, sink)),
                Source::Test => run.test(ear, sink),
                Source::File { path } => run.file(path, ear, sink),
            };
            // A source that was open and went away is tried until it is back.
            let result = loop {
                run.opened = false;
                let result = open(&mut run, &mut ear, &mut sink);
                let came = run.opened;
                match result {
                    Err(why) if live && (came || run.away) && !run.stopped() => {
                        if came {
                            run.end_recording(Some("the input went away".into()), &mut sink);
                            ear.reset();
                            ear.take().into_iter().for_each(&mut sink);
                            sink(Heard::Away { why });
                        }
                        run.away = true;
                        run.rest();
                    }
                    result => break result,
                }
            };
            run.end_recording(None, &mut sink);
            let why = result.err().filter(|_| !run.stopped());
            // A message that was coming in is over.
            if matches!(
                ear.reader,
                Reader::Navtex(_)
                    | Reader::Pages(_)
                    | Reader::Calls(_)
                    | Reader::Pictures(_)
                    | Reader::Hamdrm(_)
                    | Reader::Fax(..)
                    | Reader::Voice(_)
            ) {
                ear.reset();
                ear.take().into_iter().for_each(&mut sink);
            }
            sink(Heard::Ended { why });
        });
        Ok(Self {
            stop,
            wanted,
            tape,
            gain,
            detail,
            thread: Some(thread),
        })
    }

    /// Read something else in the same audio.
    ///
    /// # Errors
    ///
    /// The mode has no decoder. The one in use stays.
    pub fn read(&self, reading: Reading) -> Result<(), String> {
        reader(&reading, &mut Vec::new())?;
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = Some(reading);
        Ok(())
    }
}

impl Receiver {
    /// Write what is received from now on to a WAV file at `path`, for at most
    /// `longest`. A recording that runs is ended first.
    pub fn record(&self, path: PathBuf, longest: Duration, list: Option<Listing>) {
        let longest = longest.min(LONGEST_RECORDING);
        self.tape(Tape::Start {
            path,
            longest,
            list,
        });
    }

    /// Make what the decoders hear louder or quieter, by at most
    /// [`MAX_GAIN_DB`]. The level shown and recordings stay as they came in.
    pub fn gain(&self, db: f32) {
        let db = if db.is_finite() { db } else { 0.0 };
        let gain = 10.0_f32.powf(db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB) / 20.0);
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// What the spectrum lines tell apart from now on. The decoders do not
    /// go by them.
    pub fn detail(&self, detail: Detail) {
        self.detail.store(detail as u32, Ordering::Relaxed);
    }

    /// End the recording, if there is one.
    pub fn stop_recording(&self) {
        self.tape(Tape::Stop);
    }

    fn tape(&self, tape: Tape) {
        *self.tape.lock().unwrap_or_else(PoisonError::into_inner) = Some(tape);
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Run {
    stop: Arc<AtomicBool>,
    wanted: Arc<Mutex<Option<Reading>>>,
    tape: Arc<Mutex<Option<Tape>>>,
    gain: Arc<AtomicU32>,
    detail: Arc<AtomicU32>,
    recorder: Option<Taping>,
    /// The source gave audio since it was tried last.
    opened: bool,
    /// It went away before.
    away: bool,
}

/// How long to wait before a source that went away is tried again.
const AGAIN: Duration = Duration::from_secs(2);

/// A recording under way.
struct Taping {
    to: Recorder,
    longest: Duration,
    told: u64,
    room_s: Option<f64>,
    looked: Instant,
    list: Option<Listing>,
}

/// How often to ask how much room the disk has.
const LOOK_EVERY: Duration = Duration::from_secs(10);

impl Taping {
    /// See how much room there is. True when the recording should end now, so
    /// that this computer keeps working.
    fn look(&mut self) -> bool {
        self.looked = Instant::now();
        let left = self.longest.as_secs_f64() - self.to.seconds();
        let end;
        (self.room_s, end) = room(self.to.room_s(), left);
        end
    }
}

/// What to warn of, and whether to end, with room for `room_s` when up to
/// `left_s` is still to come. A disk that does not say is no reason to stop.
fn room(room_s: Option<f64>, left_s: f64) -> (Option<f64>, bool) {
    (
        room_s.filter(|room| *room < left_s),
        room_s.is_some_and(|room| room <= 0.0),
    )
}

type Sink<'a> = &'a mut dyn FnMut(Heard);

impl Run {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Wait before the source is tried again.
    fn rest(&self) {
        let until = Instant::now() + AGAIN;
        while !self.stopped() && Instant::now() < until {
            thread::sleep(POLL);
        }
    }

    fn hear(
        &mut self,
        ear: &mut Ear,
        samples: &[f32],
        rate: SampleRate,
        sink: Sink<'_>,
    ) -> Result<(), String> {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reading) = wanted.take() {
            ear.change(&reading)?;
        }
        drop(wanted);
        ear.gain = f32::from_bits(self.gain.load(Ordering::Relaxed));
        ear.detail = Detail::from_number(self.detail.load(Ordering::Relaxed));
        ear.push(samples, rate).map_err(|e| e.to_string())?;
        ear.take().into_iter().for_each(&mut *sink);
        self.record(ear, samples, rate, sink);
        Ok(())
    }

    /// Do what the operator asked about recording, and record. A fault ends
    /// the recording and not the receiver.
    fn record(&mut self, ear: &Ear, samples: &[f32], rate: SampleRate, sink: Sink<'_>) {
        // Messages to other people's pagers are shown and never kept.
        let pages = matches!(ear.reader, Reader::Pages(_));
        let tape = self
            .tape
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if tape.is_some() {
            self.end_recording(None, sink);
        }
        let mut full = false;
        if let Some(Tape::Start {
            path,
            longest,
            list,
        }) = tape
        {
            let length_ms = samples.len() as i64 * 1_000 / i64::from(rate.hz());
            let started = if pages {
                Err("pages are not recorded".into())
            } else {
                Recorder::start(&path, rate, now_ms() + ear.shift_ms - length_ms)
                    .map_err(|e| e.to_string())
            };
            match started {
                Ok(to) => {
                    let mut taping = Taping {
                        to,
                        longest,
                        told: u64::MAX,
                        room_s: None,
                        looked: Instant::now(),
                        list,
                    };
                    full = taping.look();
                    self.recorder = Some(taping);
                }
                Err(why) => sink(Heard::Recorded {
                    path: path.display().to_string(),
                    why: Some(why),
                }),
            }
        }
        let Some(taping) = &mut self.recorder else {
            return;
        };
        let why = if pages {
            Some("pages are not recorded".into())
        } else if let Err(e) = taping.to.push(samples) {
            Some(e.to_string())
        } else if full || (taping.looked.elapsed() >= LOOK_EVERY && taping.look()) {
            Some("the disk is nearly full".into())
        } else if taping.to.seconds() >= taping.longest.as_secs_f64() {
            Some("it is as long as you allowed".into())
        } else {
            None
        };
        if why.is_some() {
            return self.end_recording(why, sink);
        }
        let seconds = taping.to.seconds();
        if seconds as u64 != taping.told {
            taping.told = seconds as u64;
            sink(Heard::Recording {
                path: taping.to.path().display().to_string(),
                seconds,
                room_s: taping.room_s,
            });
        }
    }

    fn end_recording(&mut self, why: Option<String>, sink: Sink<'_>) {
        if let Some(Taping { to, list, .. }) = self.recorder.take() {
            let files = to.files();
            let path = to.path().display().to_string();
            let why = to.finish().err().map(|e| e.to_string()).or(why);
            if let Some(list) = list {
                list.add(files);
            }
            sink(Heard::Recorded { path, why });
        }
    }

    /// Audio was lost, and the recording goes on.
    fn lost(&mut self, samples: u64, sink: Sink<'_>) {
        let fault = self.recorder.as_mut().map(|t| t.to.skip(samples));
        if let Some(Err(e)) = fault {
            self.end_recording(Some(e.to_string()), sink);
        }
        sink(Heard::Gap { samples });
    }

    fn file(&mut self, path: &Path, ear: &mut Ear, sink: Sink<'_>) -> Result<(), String> {
        let mut file = Recording::open(path)?;
        let rate = file.rate();
        let name = path.file_name().unwrap_or(path.as_os_str());
        sink(Heard::Started {
            source: name.to_string_lossy().into_owned(),
            rate_hz: rate.hz(),
        });
        // Without a time it starts at midnight, as on the command line.
        ear.shift_ms = file.start_ms().unwrap_or(0) - now_ms();
        let step = Duration::from_millis(50);
        let count = rate.hz() as usize / 20;
        let (started, mut played) = (Instant::now(), Duration::ZERO);
        let of = file.seconds();
        let mut over = Duration::ZERO;
        // A little silence lets the last text come out.
        while !self.stopped() && over < AFTER_FILE {
            let mut block = file.read(count).map_err(|e| e.to_string())?;
            if block.len() < count {
                over += step;
                block.resize(count, 0.0);
            }
            if played.subsec_millis() == 0 {
                let seconds = played.as_secs_f64().min(of);
                sink(Heard::Playing { seconds, of });
            }
            played += step;
            thread::sleep(played.saturating_sub(started.elapsed()));
            self.hear(ear, &block, rate, sink)?;
        }
        if !self.stopped() {
            sink(Heard::Played);
        }
        Ok(())
    }

    fn device(&mut self, name: Option<&str>, ear: &mut Ear, sink: Sink<'_>) -> Result<(), String> {
        let ring = Arc::new(SpscRing::new(samples_for(SampleRate::HZ_48K, HELD_MS)));
        let stream = open_input(name, Arc::clone(&ring)).map_err(|e| e.to_string())?;
        let rate =
            SampleRate::new(stream.format().sample_rate_hz).ok_or("the device has no rate")?;
        self.opened = true;
        sink(Heard::Started {
            source: stream.format().device.clone(),
            rate_hz: rate.hz(),
        });
        let mut lost = 0;
        let mut block = vec![0.0; 4096];
        while !self.stopped() {
            // Looked at before the ring, so what arrived before a fault is read.
            let fault = stream.fault();
            loop {
                let n = ring.pop_slice(&mut block);
                if n == 0 {
                    break;
                }
                self.hear(ear, &block[..n], rate, sink)?;
            }
            if stream.dropped() > lost {
                self.lost(stream.dropped() - lost, sink);
                lost = stream.dropped();
            }
            if let Some(fault) = fault {
                return Err(fault);
            }
            thread::sleep(POLL);
        }
        Ok(())
    }

    fn stream(&mut self, addr: SocketAddr, ear: &mut Ear, sink: Sink<'_>) -> Result<(), String> {
        if !addr.ip().is_loopback() {
            return Err(format!("{addr} is not on this computer"));
        }
        let mut request = StreamRequest::new("FathomDigital", Payload::Audio);
        request.queue_blocks = HELD_BLOCKS;
        let mut client = StreamClient::connect(addr, &request, CONNECT_TIMEOUT)
            .map_err(|e| format!("no receive stream at {addr}: {e}"))?;
        let rate =
            SampleRate::new(client.agreement().sample_rate).ok_or("the stream has no rate")?;
        self.opened = true;
        sink(Heard::Started {
            source: format!("receive stream at {addr}"),
            rate_hz: rate.hz(),
        });
        // Reading waits for the next block, so a stop closes it from outside.
        let close = client.closer().map_err(|e| e.to_string())?;
        let (stop, over) = (Arc::clone(&self.stop), Arc::new(AtomicBool::new(false)));
        let done = Arc::clone(&over);
        let watch = thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) && !done.load(Ordering::SeqCst) {
                thread::sleep(POLL);
            }
            close();
        });
        let mut epoch = None;
        let mut dial = None;
        let ended = loop {
            let step = match client.next_event() {
                Ok(Some(Event::Block(block))) => {
                    if block.discontinuity || epoch.is_some_and(|epoch| epoch != block.epoch) {
                        ear.reset();
                        if epoch.is_some() {
                            sink(Heard::Retuned);
                        }
                    }
                    epoch = Some(block.epoch);
                    if dial != Some(block.center_hz) {
                        dial = Some(block.center_hz);
                        sink(Heard::Dial {
                            hz: block.center_hz,
                        });
                    }
                    self.hear(ear, &block.values, rate, sink)
                }
                Ok(Some(Event::Gap { samples, .. })) => {
                    ear.reset();
                    self.lost(samples, sink);
                    Ok(())
                }
                Ok(Some(Event::Ended(reason))) => Err(format!("the stream ended: {reason}")),
                Ok(None) => Err("the source closed the stream".into()),
                Err(e) => Err(e.to_string()),
            };
            if step.is_err() || self.stopped() {
                break step;
            }
        };
        over.store(true, Ordering::SeqCst);
        let _ = watch.join();
        ended
    }

    fn test(&mut self, ear: &mut Ear, sink: Sink<'_>) -> Result<(), String> {
        let mut rate = test_rate(&ear.test);
        let started_at = |rate: SampleRate| Heard::Started {
            source: "test signals".into(),
            rate_hz: rate.hz(),
        };
        sink(started_at(rate));
        let (started, mut played) = (Instant::now(), Duration::ZERO);
        let step = Duration::from_millis(50);
        let mut count = rate.hz() as usize / 20;
        let (mut mode, mut audio, mut at) = (String::new(), Vec::new(), 0);
        let mut minute_ms = None;
        while !self.stopped() {
            if audio.is_empty() || mode != ear.test {
                mode.clone_from(&ear.test);
                if test_rate(&mode) != rate {
                    rate = test_rate(&mode);
                    count = rate.hz() as usize / 20;
                    sink(started_at(rate));
                }
                audio = test_audio(&mode, rate).map_err(|e| e.to_string())?;
                at = 0;
                minute_ms = None;
            }
            // Periods have to lie on the clock.
            if PeriodMode::named(&mode).is_some() {
                let started_ms = now_ms() - started.elapsed().as_millis() as i64;
                let from = started_ms + played.as_millis() as i64 - step.as_millis() as i64;
                at = (from * i64::from(rate.hz()) / 1_000).rem_euclid(audio.len() as i64) as usize;
            }
            // The time of the clock, and after a minute the next one.
            if mode == "wwv" && at == 0 {
                let begins_ms = match minute_ms {
                    Some(ms) => ms + 60_000,
                    None => now_ms() - step.as_millis() as i64,
                };
                audio = test_time(begins_ms.div_euclid(1_000), rate);
                if minute_ms.is_none() {
                    at = begins_ms.rem_euclid(1_000) as usize / 50 * count;
                }
                minute_ms = Some(begins_ms);
            }
            let block: Vec<f32> = (at..at + count).map(|n| audio[n % audio.len()]).collect();
            at = (at + count) % audio.len();
            self.hear(ear, &block, rate, sink)?;
            played += step;
            thread::sleep(played.saturating_sub(started.elapsed()));
        }
        Ok(())
    }
}

/// The fastest kinds of packet need more than the others.
fn test_rate(mode: &str) -> SampleRate {
    match packet_speed(mode) {
        _ if mode == "ax100" => SampleRate::HZ_48K,
        Some(speed) if speed.least_rate_hz() > 12_000 => SampleRate::HZ_48K,
        _ => SampleRate::HZ_12K,
    }
}

/// The mode of the test signals for `reading`. Empty is a mixture.
fn test_mode(reading: &Reading) -> String {
    let mode = match reading {
        Reading::FindPsk | Reading::FindRtty => "",
        Reading::FindTones { .. } => "mfsk16",
        Reading::One { mode, .. } if mode == "psk31" || mode == "rtty-45" => "",
        Reading::One { mode, .. }
        | Reading::Packet { mode, .. }
        | Reading::Periods { mode, .. }
        | Reading::Broadcast { mode, .. }
        | Reading::Letters { mode, .. } => mode,
        Reading::Pages => "pocsag",
        Reading::Calls => "ale-2g",
        Reading::Telemetry => "funcube",
        Reading::Frames => "ax100",
        Reading::Hades => "hades",
        Reading::Pictures => "sstv",
        Reading::Hamdrm => "hamdrm",
        Reading::Time { .. } => "wwv",
        Reading::Fax { .. } => "wefax",
        Reading::Voice { .. } => "freedv",
    };
    mode.into()
}

/// The made-up signals that **Test signals** plays for `reading`, once, and
/// their rate.
///
/// # Errors
///
/// The mode has no encoder.
pub fn test_signal(reading: &Reading) -> Result<(Vec<f32>, SampleRate), ModeError> {
    let mode = test_mode(reading);
    let rate = test_rate(&mode);
    Ok((test_audio(&mode, rate)?, rate))
}

/// Made-up signals to be played over and over.
fn test_audio(mode: &str, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    if let Some(ft) = ft_mode(mode) {
        if ft.is_js8() {
            return test_messages(ft, rate);
        }
        return test_periods(ft, rate);
    }
    if mode == "wspr" {
        return test_beacons(rate);
    }
    if let Some(jt) = jt_mode(mode) {
        return test_minute(jt, rate);
    }
    if let Some(kind) = HellKind::named(mode) {
        return test_letters(kind, rate);
    }
    let text = match mode {
        "" => return Ok(test_signals()?.0),
        "pocsag" => return test_pages(rate),
        "ale-2g" => return test_calls(rate),
        "funcube" => return test_telemetry(rate),
        "ax100" => return test_frames(rate),
        "hades" => return test_satellite(rate),
        "sstv" => return test_pictures(rate),
        "hamdrm" => return crate::hamdrm::test_audio(rate).map_err(ModeError::Message),
        "wefax" => return Ok(test_fax(rate)),
        "freedv" => return Ok(test_voice(rate)),
        "wwv" => return Ok(test_time(now_ms() / 1_000, rate)),
        "navtex" => "ZCZC XA07\nTEST ONLY. NOT A REAL WARNING.\nLIGHT BUOY 4 UNLIT.\nNNNN\n\n",
        "sitor-b" => "TEST ONLY. NOT A REAL BROADCAST.\nRYRYRY 0123456789\n\n",
        _ if packet_speed(mode).is_some() => {
            "N0CALL>APRS,WIDE1-1:=4130.00N/07230.00W-Test signal, not on the air\n\
             K1ABC>APRS:>Test signal, not on the air"
        }
        _ => "\r\nRYRYRY CQ TEST de N0CALL N0CALL FN31 k\r\n",
    };
    let mut encoder = open_encoder(mode)?;
    if let Some(speed) = rtty_speed(mode) {
        // Where the window looks first.
        let mut config = RttyConfig::new(speed);
        config.centre_hz = 1_000.0;
        encoder = Box::new(RttyEncoder::new(config));
    }
    if let Some(mut config) = tones_config(mode) {
        // MT63 has a usual place of its own.
        if !mode.starts_with("mt63") {
            config.centre_hz = 1_000.0;
        }
        encoder = Box::new(TonesEncoder::new(config));
    }
    let mut pcm = Vec::new();
    encoder.encode(text, rate, &mut pcm)?;
    pcm.resize(pcm.len() + 2 * rate.hz() as usize, 0.0);
    Ok(in_noise(pcm))
}

fn in_noise(mut pcm: Vec<f32>) -> Vec<f32> {
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.1 * *sample + 0.01 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    pcm
}

const TEST_LETTERS: &str = "CQ TEST de N0CALL N0CALL FN31 k   ";

fn test_letters(kind: HellKind, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let mut pcm = Vec::new();
    HellEncoder::new(HellConfig::of(kind)).encode(TEST_LETTERS, rate, &mut pcm)?;
    Ok(in_noise(pcm))
}

/// Two PSK signals and one RTTY signal in noise, to be played over and over.
fn test_signals() -> Result<(Vec<f32>, SampleRate), ModeError> {
    let rate = SampleRate::HZ_12K;
    let mut slow = PskConfig::new(PskSpeed::ALL[0], false);
    slow.centre_hz = 820.0;
    let mut other = slow;
    other.centre_hz = 1_240.0;
    let mut rtty = RttyConfig::new(RttySpeed::Baud45);
    rtty.centre_hz = 2_210.0;
    let signals: [(Box<dyn ModeEncoder>, &str, f32); 3] = [
        (
            Box::new(PskEncoder::new(slow)),
            "CQ CQ CQ de N0CALL N0CALL FN31 pse k\r\n",
            0.10,
        ),
        (
            Box::new(PskEncoder::new(other)),
            "N0CALL de N0CALL test signal, not on the air\r\n",
            0.03,
        ),
        (
            Box::new(RttyEncoder::new(rtty)),
            "\r\nRYRYRY CQ TEST DE N0CALL N0CALL FN31 K\r\n",
            0.06,
        ),
    ];
    let mut mixed: Vec<f32> = Vec::new();
    for (mut encoder, text, gain) in signals {
        let mut pcm = vec![0.0; rate.hz() as usize];
        encoder.encode(text, rate, &mut pcm)?;
        mixed.resize(mixed.len().max(pcm.len() + rate.hz() as usize), 0.0);
        for (out, sample) in mixed.iter_mut().zip(&pcm) {
            *out += gain * sample;
        }
    }
    let mut x = 1u32;
    for sample in &mut mixed {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample += 0.01 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok((mixed, rate))
}

/// A made-up chart of about a minute, with its control signals.
fn test_fax(rate: SampleRate) -> Vec<f32> {
    let (density, mut pcm) = (Density::Ioc576, Vec::new());
    let sending = Sending {
        density,
        lpm: 120,
        half: false,
        narrow: false,
    };
    wefax::simulate(&wefax::test_chart(density, 150), sending, rate, &mut pcm);
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.3 * *sample + 0.03 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    pcm
}

/// A minute of a time signal from `utc_s` on, in noise.
/// Vowels in a little noise, and a pause.
fn test_voice(rate: SampleRate) -> Vec<f32> {
    let (over, from) = freedv::example();
    let mut pcm = freedv::Rate::new(from.hz(), rate.hz()).run(&over);
    pcm.resize(pcm.len() + 2 * rate.hz() as usize, 0.0);
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.5 * *sample + 0.02 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    pcm
}

fn test_time(utc_s: i64, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    wwv::simulate(Station::Wwv, utc_s, 60, Notes::default(), rate, &mut pcm);
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.5 * *sample + 0.05 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    pcm
}

/// Two made-up pictures with pauses after them, in noise.
fn test_pictures(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let mut pcm = Vec::new();
    for mode in [SstvMode::Robot36, SstvMode::Martin2] {
        sstv::encode(mode, &sstv::test_picture(mode), rate, &mut pcm)?;
        pcm.resize(pcm.len() + 3 * rate.hz() as usize, 0.0);
    }
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.2 * *sample + 0.02 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

/// Made-up pages with a pause after them, in noise.
fn test_pages(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let sent = [
        (1_234_567, 3, "TEST ONLY. N0CALL calling K1ABC"),
        (1_000, 0, "0123 456-789"),
        (2_001, 1, ""),
    ];
    let sent = sent.map(|(address, function, text)| Sent {
        address,
        function,
        text,
    });
    let speed = PocsagSpeed::Baud1200;
    let mut pcm = Vec::new();
    PocsagEncoder { speed }.pages(&sent, rate, &mut pcm)?;
    pcm.resize(pcm.len() + 3 * rate.hz() as usize, 0.0);
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.2 * *sample + 0.05 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

/// Two frames of a made-up satellite, in noise.
fn test_telemetry(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let frames = [
        made_up(14, 1_000, 100, b"TEST ONLY. NOT FROM A SATELLITE."),
        made_up(
            13,
            1_001,
            100,
            &std::array::from_fn::<u8, 200, _>(|n| n as u8),
        ),
    ];
    let mut pcm = Vec::new();
    FuncubeEncoder::default().frames(&frames, rate, &mut pcm)?;
    pcm.resize(pcm.len() + 2 * rate.hz() as usize, 0.0);
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.2 * *sample + 0.05 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

/// A frame of a made-up satellite at each speed, in noise.
fn test_frames(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let mut pcm = Vec::new();
    for baud in ax100::BAUDS {
        let text = format!("TEST ONLY. NOT FROM A SATELLITE. {baud}");
        Ax100Encoder { baud }.frame(text.as_bytes(), rate, &mut pcm)?;
        pcm.resize(pcm.len() + rate.hz() as usize / 2, 0.0);
    }
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.2 * *sample + 0.05 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

/// A message of a made-up satellite at each speed, in noise.
fn test_satellite(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let mut pcm = Vec::new();
    for baud in hades::BAUDS {
        let text = format!("TEST ONLY. NOT FROM A SATELLITE. {baud}");
        HadesEncoder { baud }.frame(&HadesEncoder::message(&text), rate, &mut pcm)?;
        pcm.resize(pcm.len() + rate.hz() as usize / 2, 0.0);
    }
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.2 * *sample + 0.05 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

/// A made-up call, its answer and a message, with pauses and in noise.
fn test_calls(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let to = |name| AleEncoder::address(Kind::To, name);
    let is = |name| AleEncoder::address(Kind::ThisIs, name);
    let was = |name| AleEncoder::address(Kind::ThisWas, name);
    let sent = [
        [to("K1ABC")?.repeat(4), is("N0CALL")?].concat(),
        [to("N0CALL")?, is("K1ABC")?].concat(),
        [
            to("K1ABC")?,
            AleEncoder::message("TEST ONLY. NOT A REAL CALL.")?,
            was("N0CALL")?,
        ]
        .concat(),
    ];
    let mut pcm = Vec::new();
    for words in sent {
        AleEncoder.words(&words, rate, &mut pcm)?;
        pcm.resize(pcm.len() + 2 * rate.hz() as usize, 0.0);
    }
    let mut x = 1u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.2 * *sample + 0.05 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

/// Two periods of a made-up contact and other calls, in noise.
fn test_periods(mode: FtMode, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let mut mixed = Vec::new();
    let mut x = 1u32;
    for signals in [
        [
            ("CQ K1ABC FN31", 900.0, 0.02),
            ("K1ABD K1ABC -12", 1_650.0, 0.004),
            ("CQ N0CALL", 2_300.0, 0.05),
        ],
        [
            ("K1ABC K1ABD FN31", 905.0, 0.003),
            ("K1ABC K1ABD R-09", 1_650.0, 0.01),
            ("CQ TEST K1ABD FN31", 520.0, 0.006),
        ],
    ] {
        let mut period: Vec<f32> = Vec::new();
        for (text, hz, gain) in signals {
            let mut pcm = Vec::new();
            FtEncoder::new(mode, hz).encode(text, rate, &mut pcm)?;
            period.resize(pcm.len(), 0.0);
            for (out, sample) in period.iter_mut().zip(&pcm) {
                *out += gain * sample;
            }
        }
        for sample in &mut period {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *sample += 0.01 * (x as f32 / u32::MAX as f32 - 0.5);
        }
        mixed.append(&mut period);
    }
    Ok(mixed)
}

/// Messages of JS8 that begin in the same period and take one or more, in
/// noise.
fn test_messages(mode: FtMode, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let mut mixed: Vec<f32> = Vec::new();
    for (text, hz, gain) in [
        ("K1ABC FN31: CQ CQ CQ", 700.0, 0.02),
        ("K1ABD: K1ABC SNR -12", 1_200.0, 0.01),
        (
            "N0CALL: K1ABD THIS IS A TEST, NOT ON THE AIR",
            1_700.0,
            0.05,
        ),
    ] {
        let mut pcm = Vec::new();
        FtEncoder::new(mode, hz).encode(text, rate, &mut pcm)?;
        mixed.resize(mixed.len().max(pcm.len()), 0.0);
        for (out, sample) in mixed.iter_mut().zip(&pcm) {
            *out += gain * sample;
        }
    }
    let mut x = 1u32;
    for sample in &mut mixed {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample += 0.01 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(mixed)
}

/// A period of JT65, JT9 or JT4 with a strong signal and a weak one.
fn test_minute(mode: Jt, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let one = |text: &str, hz: f64, gain: f32| {
        let mut pcm = Vec::new();
        JtEncoder::new(mode, hz).encode(text, rate, &mut pcm)?;
        Ok((pcm, gain))
    };
    // The widest signals only fit over each other.
    let second = 1_900f64.min(2_900.0 - mode.width_hz());
    together(&[
        one("CQ K1ABC FN31", 500.0, 0.02)?,
        one("K1ABC K1ABD -12", second, 0.003)?,
    ])
}

/// A WSPR period with a strong signal and two weak ones.
fn test_beacons(rate: SampleRate) -> Result<Vec<f32>, ModeError> {
    let one = |text: &str, hz: f64, gain: f32| {
        let mut pcm = Vec::new();
        WsprEncoder::new(hz).encode(text, rate, &mut pcm)?;
        Ok((pcm, gain))
    };
    together(&[
        one("K1ABC FN31 37", 1_450.0, 0.02)?,
        one("K1ABD FN31 23", 1_500.0, 0.0008)?,
        one("K1ABC FN31 0", 1_562.0, 0.0015)?,
    ])
}

/// Signals of one period with their strengths, together and in noise.
fn together(signals: &[(Vec<f32>, f32)]) -> Result<Vec<f32>, ModeError> {
    let mut period: Vec<f32> = Vec::new();
    for (pcm, gain) in signals {
        period.resize(pcm.len(), 0.0);
        for (out, sample) in period.iter_mut().zip(pcm) {
            *out += gain * sample;
        }
    }
    let mut x = 1u32;
    for sample in &mut period {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample += 0.01 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(period)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use fathom_stream::{Block, StreamOffer, StreamServer};

    use fathomdigital_modes::tones::Tones;

    use fathomdigital_modes::hell::ROWS;

    use super::*;

    /// Read the test signals once, and return the text of each signal.
    fn read(reading: &Reading) -> (Vec<(f64, String)>, Vec<Heard>) {
        let (samples, rate) = test_signal(reading).unwrap();
        let mut ear = Ear::new(reading).unwrap();
        let mut all = Vec::new();
        for block in samples.chunks(700) {
            ear.push(block, rate).unwrap();
            all.extend(ear.take());
        }
        let mut signals: Vec<(u32, f64, String)> = Vec::new();
        for heard in &all {
            match heard {
                Heard::Signal { id, center_hz, .. } => {
                    signals.push((*id, *center_hz, String::new()))
                }
                Heard::Text { id, text, .. } => {
                    signals.iter_mut().find(|s| s.0 == *id).unwrap().2 += text;
                }
                _ => {}
            }
        }
        (signals.into_iter().map(|s| (s.1, s.2)).collect(), all)
    }

    #[test]
    fn a_muted_receiver_does_not_move_the_colors() {
        let mut ear = Ear::new(&Reading::FindPsk).unwrap();
        let rate = SampleRate::HZ_12K;
        let mut noise = 1_u32;
        let mut hiss = |loud: f32| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            loud * (noise as f32 / u32::MAX as f32 - 0.5)
        };
        let audio: Vec<f32> = (0..12_000).map(|_| hiss(0.05)).collect();
        let mut range = |samples: &[f32]| {
            ear.push(samples, rate).unwrap();
            let last = ear.take().into_iter().rev().find_map(|h| match h {
                Heard::Line { db_min, .. } => Some(db_min),
                _ => None,
            });
            last.unwrap()
        };
        let before = range(&audio);
        let muted = range(&vec![0.0; 60_000]);
        assert!((before - muted).abs() < 6.0, "{before} {muted}");
        assert!((range(&audio) - before).abs() < 6.0);
    }

    #[test]
    fn every_test_signal_is_found_and_read() {
        let (psk, all) = read(&Reading::FindPsk);
        assert_eq!(psk.len(), 2, "{psk:?}");
        for (hz, text) in [(820.0, "CQ de N0CALL"), (1_240.0, "not on the air")] {
            let found = psk.iter().find(|s| (s.0 - hz).abs() < 5.0).unwrap();
            assert!(found.1.contains(text), "{found:?}");
        }
        let (rtty, _) = read(&Reading::FindRtty);
        assert_eq!(rtty.len(), 1, "{rtty:?}");
        assert!(rtty[0].1.contains("DE N0CALL"), "{rtty:?}");
        let (tones, _) = read(&Reading::FindTones { reverse: false });
        assert_eq!(tones.len(), 1, "{tones:?}");
        assert!((tones[0].0 - 1_000.0).abs() < 5.0, "{tones:?}");
        assert!(tones[0].1.contains("de N0CALL N0CALL FN31"), "{tones:?}");

        // The spectrum has its strongest bin at the strongest signal.
        let lines: Vec<_> = all
            .iter()
            .filter_map(|h| match h {
                Heard::Line {
                    levels, hz_per_bin, ..
                } => Some((levels, *hz_per_bin)),
                _ => None,
            })
            .collect();
        let (levels, hz) = lines[lines.len() / 2];
        assert!((levels.len() as f32 * hz - TOP_HZ).abs() < 2.0 * hz);
        let top = (0..levels.len()).max_by_key(|&bin| levels[bin]).unwrap();
        assert!(
            (top as f32 * hz - 820.0).abs() < 40.0,
            "{}",
            top as f32 * hz
        );
    }

    #[test]
    fn one_signal_is_read_where_the_operator_points() {
        let at = |mode: &str, center_hz| Reading::One {
            mode: mode.into(),
            center_hz: Some(center_hz),
            shift_hz: None,
            reverse: false,
            since_ms: None,
        };
        let (one, _) = read(&at("psk31", 1_240.0));
        assert!(one[0].1.contains("test signal"), "{one:?}");
        // Another choice ends what was named before.
        let mut ear = Ear::new(&at("psk31", 1_240.0)).unwrap();
        ear.change(&at("rtty-45", 2_210.0)).unwrap();
        let news = ear.take();
        assert_eq!(news.len(), 3);
        assert_eq!(news[1], Heard::Lost { id: 0 });
        assert!(ear.change(&at("ft8", 1_000.0)).is_err());
        assert!(Ear::new(&at("ft8", 1_000.0)).is_err());
        assert!(Ear::new(&at("psk31", 20_000.0)).is_err());
        assert!(Ear::new(&at("psk31", f64::NAN)).is_err());
    }

    #[test]
    fn a_picture_in_packets_grows_and_says_what_is_missing() {
        let rate = SampleRate::HZ_48K;
        let reading = Reading::Packet {
            mode: "packet-9600".into(),
            center_hz: None,
        };
        let mut ear = Ear::new(&reading).unwrap();
        let mut sent = ssdv::made_up("N0CALL", 7, 10, 8);
        assert!(sent.len() > 3);
        sent.remove(1);
        for packet in &sent {
            let frame = packet::Frame::ui("N0CALL", "SSDV", &[], packet).unwrap();
            let mut pcm = Vec::new();
            let speed = packet_speed("packet-9600").unwrap();
            packet::audio::modulate(&frame, speed, rate, &mut pcm).unwrap();
            pcm.resize(pcm.len() + 4_800, 0.0);
            ear.push(&pcm, rate).unwrap();
        }
        let seen: Vec<_> = (ear.take().into_iter())
            .filter_map(|news| match news {
                Heard::Ssdv {
                    call,
                    picture,
                    packets,
                    missing,
                    ended,
                    jpeg,
                    ..
                } => {
                    assert_eq!((call.as_str(), picture), ("N0CALL", 7));
                    assert!(base64::decode(&jpeg).unwrap().starts_with(&[0xFF, 0xD8]));
                    Some((packets, missing, ended))
                }
                _ => None,
            })
            .collect();
        assert_eq!(seen[..2], [(1, 0, false), (2, 1, false)]);
        assert_eq!(seen.last(), Some(&(sent.len(), 1, true)));
    }

    #[test]
    fn an_announced_message_is_read_from_its_start() {
        let rate = SampleRate::HZ_12K;
        for id in [
            "olivia-8-250",
            "psk31",
            "rtty-45",
            "mfsk16",
            "mt63-1000-short",
        ] {
            let mut pcm = rsid::before(id, 1_500.0, false, rate).unwrap();
            let config = Keyboard::new(id, Some(1_500.0), None, false).unwrap();
            let mut encoder: Box<dyn ModeEncoder> = match config {
                Keyboard::Rtty(config) => Box::new(RttyEncoder::new(config)),
                Keyboard::Psk(config) => Box::new(PskEncoder::new(config)),
                Keyboard::Tones(config) => Box::new(TonesEncoder::new(config)),
                Keyboard::Hell(_) => unreachable!(),
            };
            let text = "FROM THE START DE N0CALL";
            encoder.encode(text, rate, &mut pcm).unwrap();
            pcm.resize(pcm.len() + 24_000, 0.0);
            let mut ear = Ear::new(&Reading::FindPsk).unwrap();
            let mut since = None;
            // Taken three seconds after it was told.
            let mut parts = pcm.chunks(500).enumerate();
            for (n, part) in &mut parts {
                ear.push_at(part, rate, n as i64 * 1_000 / 24).unwrap();
                for news in ear.take() {
                    if let Heard::Announced {
                        mode,
                        center_hz,
                        at_ms,
                        reversed,
                        ..
                    } = news
                    {
                        assert_eq!((mode, reversed), (Some(id), false));
                        since = Some((n, center_hz.round(), at_ms));
                    }
                }
                if since.is_some_and(|(told, ..)| n == told + 72) {
                    break;
                }
            }
            let (_, center_hz, at_ms) = since.expect(id);
            ear.change(&Reading::One {
                mode: id.into(),
                center_hz: Some(center_hz),
                shift_hz: None,
                reverse: false,
                since_ms: Some(at_ms),
            })
            .unwrap();
            for (n, part) in parts {
                ear.push_at(part, rate, n as i64 * 1_000 / 24).unwrap();
            }
            let mut read = String::new();
            for news in ear.take() {
                if let Heard::Text { text, .. } = news {
                    read += &text;
                }
            }
            assert!(read.contains(text), "{id}: {read:?}");
            // After a retune there is nothing to go back to.
            ear.reset();
            assert!(ear.announced.after(at_ms).is_none());
        }
    }

    #[test]
    fn broadcasts_are_read_and_cannot_be_sent() {
        let rate = SampleRate::HZ_12K;
        let audio = test_audio("navtex", rate).unwrap();
        let reading = |mode: &str| Reading::Broadcast {
            mode: mode.into(),
            center_hz: None,
            reverse: false,
        };
        let mut ear = Ear::new(&reading("navtex")).unwrap();
        let mut whole = Vec::new();
        for _ in 0..2 {
            for block in audio.chunks(600) {
                ear.push(block, rate).unwrap();
                for heard in ear.take() {
                    if let Heard::Navtex {
                        title,
                        text,
                        state: "complete",
                        repeat,
                        message,
                        ..
                    } = heard
                    {
                        assert!(title.starts_with("XA07 | station X"), "{title}");
                        assert!(text.ends_with("BUOY 4 UNLIT."), "{text}");
                        whole.push((message, repeat));
                    }
                }
            }
        }
        assert_eq!(whole.iter().map(|w| w.1).collect::<Vec<_>>(), [false, true]);
        assert!(whole[0].0 < whole[1].0);

        let mut ear = Ear::new(&reading("sitor-b")).unwrap();
        ear.push(&audio, rate).unwrap();
        let text: String = ear
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Text { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert!(text.starts_with("ZCZC XA07"), "{text}");
        assert!(Ear::new(&reading("psk31")).is_err());

        // What the composer sends with.
        for mode in ["navtex", "sitor-b"] {
            assert!(Keyboard::new(mode, None, None, false).is_err());
        }
    }

    #[test]
    fn pages_are_read_and_cannot_be_sent() {
        let rate = SampleRate::HZ_12K;
        let mut ear = Ear::new(&Reading::Pages).unwrap();
        for block in test_pages(rate).unwrap().chunks(600) {
            ear.push(block, rate).unwrap();
        }
        let pages: Vec<(String, String)> = ear
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Page { title, text, .. } => Some((title, text)),
                _ => None,
            })
            .collect();
        assert_eq!(pages.len(), 3, "{pages:?}");
        assert_eq!(pages[0].1, "TEST ONLY. N0CALL calling K1ABC");
        assert_eq!(pages[2].0, "2001 | function 1 | 1200 baud | no message");
        assert!(Keyboard::new("pocsag", None, None, false).is_err());
    }

    #[test]
    fn telemetry_is_read_and_cannot_be_sent() {
        let rate = SampleRate::HZ_12K;
        let mut ear = Ear::new(&Reading::Telemetry).unwrap();
        for block in test_telemetry(rate).unwrap().chunks(600) {
            ear.push(block, rate).unwrap();
        }
        let titles: Vec<String> = ear
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Page { mode, title, .. } => Some(format!("{mode}: {title}")),
                _ => None,
            })
            .collect();
        assert_eq!(
            titles,
            [
                "funcube: FUNcube-1 | message 1 | sequence 1000",
                "funcube: FUNcube-1 | high resolution data 1 of 3 | sequence 1001",
            ]
        );
        assert!(Keyboard::new("funcube", None, None, false).is_err());
    }

    #[test]
    fn frames_of_satellites_are_read_at_every_speed_and_cannot_be_sent() {
        let (pcm, rate) = test_signal(&Reading::Frames).unwrap();
        let mut ear = Ear::new(&Reading::Frames).unwrap();
        for block in pcm.chunks(2_400) {
            ear.push(block, rate).unwrap();
        }
        let read: Vec<String> = ear
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Page { mode, title, .. } => Some(format!("{mode}: {title}")),
                _ => None,
            })
            .collect();
        assert_eq!(read.len(), 4, "{read:?}");
        assert_eq!(read[0], "ax100: AX.100 | 1200 baud | 37 bytes | 0 repaired");
        assert!(Keyboard::new("ax100", None, None, false).is_err());
    }

    #[test]
    fn packets_of_hades_satellites_are_read_at_every_speed_and_cannot_be_sent() {
        let (pcm, rate) = test_signal(&Reading::Hades).unwrap();
        let mut ear = Ear::new(&Reading::Hades).unwrap();
        for block in pcm.chunks(2_400) {
            ear.push(block, rate).unwrap();
        }
        let read: Vec<String> = ear
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Page { title, text, .. } => Some(format!("{title}: {text}")),
                _ => None,
            })
            .collect();
        assert_eq!(read.len(), 4, "{read:?}");
        let first = "HADES-L | message | clock 00:01:00 | 200 baud: Message 1\nTEST ONLY.";
        assert!(read[0].starts_with(first), "{read:?}");
        assert!(Keyboard::new("hades", None, None, false).is_err());
    }

    #[test]
    fn calls_between_stations_are_read_and_cannot_be_sent() {
        let rate = SampleRate::HZ_12K;
        let mut ear = Ear::new(&Reading::Calls).unwrap();
        for block in test_calls(rate).unwrap().chunks(600) {
            ear.push(block, rate).unwrap();
        }
        let calls: Vec<(String, String)> = ear
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Page {
                    mode, title, text, ..
                } => {
                    assert_eq!(mode, "ale-2g");
                    Some((title, text))
                }
                _ => None,
            })
            .collect();
        let want = [
            ("TO K1ABC | THIS IS N0CALL", ""),
            ("TO N0CALL | THIS IS K1ABC", ""),
            ("TO K1ABC | THIS WAS N0CALL", "TEST ONLY. NOT A REAL CALL."),
        ]
        .map(|(title, text)| (title.to_string(), text.to_string()));
        assert_eq!(calls, want);
        assert!(Keyboard::new("ale-2g", None, None, false).is_err());
    }

    /// Everything heard until `last`, which is the last of it.
    fn until(news: &std::sync::mpsc::Receiver<Heard>, last: impl Fn(&Heard) -> bool) -> Vec<Heard> {
        let mut all = Vec::new();
        loop {
            let heard = news.recv_timeout(Duration::from_secs(40)).unwrap();
            let over = last(&heard);
            all.push(heard);
            if over {
                return all;
            }
        }
    }

    fn start(source: Source, reading: &Reading) -> (Receiver, std::sync::mpsc::Receiver<Heard>) {
        let (tell, news) = std::sync::mpsc::channel();
        let receiver = Receiver::start(source, reading, move |heard| {
            let _ = tell.send(heard);
        });
        (receiver.unwrap(), news)
    }

    #[test]
    fn a_recording_is_played_with_the_times_it_had() {
        let name = format!("fathomdigital-played-{}.wav", std::process::id());
        let path = std::env::temp_dir().join(name);
        let rate = SampleRate::HZ_12K;
        let noon = 20_000 * 86_400_000 + 43_200_000;
        // One FT4 period, from a second before it.
        let audio = test_periods(FtMode::Ft4, rate).unwrap();
        let mut to = Recorder::start(&path, rate, noon - 1_000).unwrap();
        to.push(&vec![0.0; 12_000]).unwrap();
        to.push(&audio[..75_000]).unwrap();
        to.finish().unwrap();
        let reading = Reading::Periods {
            mode: "ft4".into(),
            depth: "fast".into(),
            clock_ms: 0,
            focus_hz: None,
            top_hz: None,
            expect: Expected::default(),
        };
        let (_receiver, news) = start(Source::File { path: path.clone() }, &reading);
        let all = until(&news, |h| matches!(h, Heard::Ended { .. }));
        let _ = std::fs::remove_file(&path);
        let read: Vec<(i64, usize)> = all
            .iter()
            .filter_map(|h| match h {
                Heard::Period {
                    start_ms, messages, ..
                } if !messages.is_empty() => Some((*start_ms, messages.len())),
                _ => None,
            })
            .collect();
        assert_eq!(read, [(noon, 3)]);
        assert!(all.contains(&Heard::Played));
        assert_eq!(all.last(), Some(&Heard::Ended { why: None }));
        let (_receiver, missing) = start(Source::File { path }, &Reading::FindPsk);
        let all = until(&missing, |h| matches!(h, Heard::Ended { .. }));
        assert!(matches!(all.last(), Some(Heard::Ended { why: Some(_) })));
    }

    #[test]
    fn a_recording_starts_and_ends_when_asked_and_pages_are_never_kept() {
        let dir = std::env::temp_dir().join(format!("fathomdigital-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (receiver, news) = start(Source::Test, &Reading::FindPsk);
        let hour = Duration::from_secs(3_600);
        let ended = |h: &Heard| matches!(h, Heard::Recorded { .. });
        let why = |all: &[Heard]| match all.last() {
            Some(Heard::Recorded { why, .. }) => why.clone(),
            _ => unreachable!(),
        };
        let listed = Listing {
            library: dir.join("library"),
            freq_hz: Some(14_070_000),
            mode: "BPSK31".into(),
        };
        receiver.record(dir.join("a.wav"), hour, Some(listed));
        until(
            &news,
            |h| matches!(h, Heard::Recording { seconds, .. } if *seconds >= 1.0),
        );
        receiver.stop_recording();
        assert_eq!(why(&until(&news, ended)), None);
        let file = Recording::open(&dir.join("a.wav")).unwrap();
        assert!((1.0..3.0).contains(&file.seconds()));
        assert!((now_ms() - file.start_ms().unwrap()) < 20_000);
        let list = fathom_recordings::list(&dir.join("library")).unwrap();
        let entry = &list[0].recording;
        assert_eq!((list.len(), &*entry.mode), (1, "BPSK31"));
        assert_eq!(Some(entry.start_ms), file.start_ms());
        assert!((entry.seconds - file.seconds()).abs() < 0.01);

        receiver.record(dir.join("b.wav"), Duration::from_millis(500), None);
        let said = why(&until(&news, ended)).unwrap();
        assert!(said.contains("as long as"), "{said}");
        receiver.record(dir.join("no").join("c.wav"), hour, None);
        assert!(why(&until(&news, ended)).is_some());

        // Paging ends a recording, and none starts.
        receiver.record(dir.join("d.wav"), hour, None);
        until(&news, |h| matches!(h, Heard::Recording { .. }));
        receiver.read(Reading::Pages).unwrap();
        assert!(why(&until(&news, ended)).unwrap().contains("not recorded"));
        receiver.record(dir.join("e.wav"), hour, None);
        assert!(why(&until(&news, ended)).unwrap().contains("not recorded"));
        assert!(!dir.join("e.wav").exists());

        // The window closes: the file is ended.
        receiver.read(Reading::FindPsk).unwrap();
        receiver.record(dir.join("f.wav"), hour, None);
        until(&news, |h| matches!(h, Heard::Recording { .. }));
        drop(receiver);
        assert_eq!(why(&until(&news, ended)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_mode_reads_its_test_signals() {
        let rate = SampleRate::HZ_12K;
        let one = |mode: &str| Reading::One {
            mode: mode.into(),
            center_hz: Some(1_000.0),
            shift_hz: None,
            reverse: false,
            since_ms: None,
        };
        let packet = |mode: &str| Reading::Packet {
            mode: mode.into(),
            center_hz: None,
        };
        let mut all = vec![
            packet("packet-1200"),
            packet("packet-300"),
            packet("fsk-1200"),
            packet("bpsk-1200"),
            Reading::Broadcast {
                mode: "sitor-b".into(),
                center_hz: Some(1_700.0),
                reverse: false,
            },
        ];
        all.extend(["rtty-50", "rtty-75"].map(one));
        all.extend(Tones::ALL.map(|mode| Reading::One {
            mode: mode.id.into(),
            center_hz: (!mode.id.starts_with("mt63")).then_some(1_000.0),
            shift_hz: None,
            reverse: false,
            since_ms: None,
        }));
        for speed in ["63", "125", "250", "500"] {
            all.extend(["psk", "qpsk"].map(|kind| one(&format!("{kind}{speed}"))));
        }
        let rounds = [false, true].into_iter();
        for (small, reading) in rounds.flat_map(|small| all.iter().map(move |r| (small, r))) {
            let mut ear = Ear::new(reading).unwrap();
            let audio = test_audio(&test_mode(reading), rate).unwrap();
            // As it is, and then after a recording in Opus.
            let audio = if small {
                through_opus(&audio, rate)
            } else {
                audio
            };
            let mut said = String::new();
            for block in audio.chunks(600).chain(audio.chunks(600)) {
                ear.push(block, rate).unwrap();
                for heard in ear.take() {
                    if let Heard::Text { text, .. } | Heard::Packet { text, .. } = heard {
                        said += &text;
                    }
                }
            }
            let good = said.to_uppercase().contains("TEST");
            assert!(good, "{reading:?}, Opus {small}: {said}");
        }
    }

    /// What a recording in Opus leaves of `audio`.
    fn through_opus(audio: &[f32], rate: SampleRate) -> Vec<f32> {
        let name = format!("fathomdigital-small-{}.opus", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut to = Recorder::start(&path, rate, 0).unwrap();
        to.push(audio).unwrap();
        to.finish().unwrap();
        let read = Recording::open(&path).unwrap().read(audio.len()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read.len(), audio.len());
        read
    }

    #[test]
    fn letters_come_as_columns_and_tuning_goes_on() {
        for kind in HellKind::ALL {
            let reading = |center_hz, mode: &str| Reading::Letters {
                center_hz,
                mode: mode.into(),
            };
            let (audio, rate) = test_signal(&reading(1_000.0, kind.id())).unwrap();
            let mut ear = Ear::new(&reading(1_000.0, kind.id())).unwrap();
            let half = audio.len() / 1_200;
            let mut columns = 0;
            for (n, block) in audio.chunks(600).enumerate() {
                if n == half {
                    ear.change(&reading(1_010.0, kind.id())).unwrap();
                }
                ear.push(block, rate).unwrap();
                for heard in ear.take() {
                    match heard {
                        Heard::Columns { shades, .. } => {
                            let shades = base64::decode(&shades).unwrap();
                            assert_eq!(shades.len() % ROWS, 0);
                            columns += shades.len() / ROWS;
                        }
                        Heard::Signal { mode, .. } => assert_eq!(mode, kind.id()),
                        _ => {}
                    }
                }
            }
            let seconds = audio.len() as f64 / f64::from(rate.hz());
            let least = (seconds * kind.columns_s()).round() as usize;
            assert!((least..=least + 1).contains(&columns), "{columns} {least}");
            assert!(ear.change(&reading(50.0, kind.id())).is_err());
            assert!(ear.change(&reading(900.0, "psk31")).is_err());
            assert!(Ear::new(&reading(f64::NAN, kind.id())).is_err());
        }
        let old: Reading = serde_json::from_str(r#"{"kind":"letters","center_hz":900}"#).unwrap();
        assert!(matches!(old, Reading::Letters { mode, .. } if mode == "hell"));
    }

    #[test]
    fn speech_is_told_from_its_start_to_its_end() {
        let rate = SampleRate::HZ_12K;
        let reading: Reading = serde_json::from_str(
            r#"{"kind":"voice","speaker":"No such card","radio":{"kind":"default"}}"#,
        )
        .unwrap();
        let (audio, at) = test_signal(&reading).unwrap();
        assert_eq!(at, rate);
        let mut ear = Ear::new(&reading).unwrap();
        let mut heard = Vec::new();
        for block in audio.chunks(600) {
            ear.push(block, rate).unwrap();
            heard.extend(ear.take());
        }
        // An output that is not there is told once, and does not end anything.
        let missing = |h: &&Heard| matches!(h, Heard::Speaker { why: Some(_), .. });
        assert_eq!(heard.iter().filter(missing).count(), 1);
        let told = heard.iter().filter(|h| matches!(h, Heard::Voice { .. }));
        assert!((15..40).contains(&told.count()));
        let over = heard.iter().filter(
            |h| matches!(h, Heard::VoiceOver { finished: true, seconds, .. } if *seconds > 5.0),
        );
        assert_eq!(over.count(), 1);
        // Another output does not end an over. Another mode does.
        ear.push(&audio[..36_000], rate).unwrap();
        ear.take();
        let silent = Reading::Voice {
            speaker: None,
            radio: None,
        };
        ear.change(&silent).unwrap();
        assert_eq!(ear.take(), []);
        ear.change(&Reading::Pages).unwrap();
        let ended = Heard::VoiceOver {
            seconds: 0.0,
            started_ms: 0,
            finished: false,
        };
        let same = |h: &Heard| std::mem::discriminant(h) == std::mem::discriminant(&ended);
        assert!(ear.take().iter().any(same));
    }

    #[test]
    fn a_time_signal_says_how_far_the_clock_is_off() {
        let rate = SampleRate::HZ_12K;
        let reading = r#"{"kind":"time","dial_hz":10000000}"#;
        let mut ear = Ear::new(&serde_json::from_str(reading).unwrap()).unwrap();
        let utc = 1_800_000_000;
        let audio = [test_time(utc, rate), test_time(utc + 60, rate)].concat();
        // This clock is 300 ms ahead.
        let mut at_ms = 1_000 * utc + 300;
        let mut last = None;
        for block in audio.chunks(600) {
            at_ms += 50;
            ear.push_at(block, rate, at_ms).unwrap();
            last = ear
                .take()
                .into_iter()
                .rfind(|h| matches!(h, Heard::TimeSecond { .. }))
                .or(last);
        }
        let Some(Heard::TimeSecond {
            station,
            utc_ms,
            ahead_ms,
            second,
            held,
            ..
        }) = last
        else {
            panic!("no seconds")
        };
        assert_eq!((station, second, held), ("WWV", Some(59), false));
        assert_eq!(utc_ms, Some(1_000 * (utc + 119)));
        assert!((ahead_ms.unwrap() - 300.0).abs() < 4.0, "{ahead_ms:?}");
        // Another place starts over.
        ear.change(&Reading::Time {
            dial_hz: Some(5_000_000),
        })
        .unwrap();
        ear.push_at(&audio[..36_000], rate, at_ms).unwrap();
        assert!(!ear
            .take()
            .iter()
            .any(|h| matches!(h, Heard::TimeSecond { .. })));
    }

    #[test]
    fn fast_packet_says_when_the_source_is_too_slow() {
        let reading = Reading::Packet {
            mode: "packet-9600".into(),
            center_hz: None,
        };
        let mut ear = Ear::new(&reading).unwrap();
        let slow = SampleRate::HZ_12K;
        for _ in 0..3 {
            ear.push(&[0.0; 1_200], slow).unwrap();
        }
        let news = ear.take();
        let told = |h: &&Heard| {
            matches!(
                h,
                Heard::TooSlow {
                    rate_hz: 12_000,
                    least_hz: 19_200
                }
            )
        };
        assert_eq!(news.iter().filter(told).count(), 1);
        let rate = test_rate("packet-9600");
        ear.push(&test_audio("packet-9600", rate).unwrap(), rate)
            .unwrap();
        let packets = ear.take();
        let packets = packets.iter().filter(|h| matches!(h, Heard::Packet { .. }));
        assert_eq!(packets.count(), 2);
        // Backwards it is data, but no packet.
        let mut other = test_audio("packet-9600", rate).unwrap();
        other.reverse();
        other.retain(|s| *s != 0.0);
        for _ in 0..4 {
            ear.push(&other, rate).unwrap();
        }
        let news = ear.take();
        let told = |h: &&Heard| matches!(h, Heard::NoPackets { baud: 9_600, .. });
        assert_eq!(news.iter().filter(told).count(), 1);

        // A carrier can be somewhere else, but not outside the audio.
        for (center_hz, ok) in [(2_000.0, true), (9_000.0, false), (f64::NAN, false)] {
            let there = Reading::Packet {
                mode: "bpsk-1200".into(),
                center_hz: Some(center_hz),
            };
            assert_eq!(ear.change(&there).is_ok(), ok, "{center_hz}");
        }
    }

    #[test]
    fn the_lines_tell_close_tones_or_short_ones_apart() {
        let rate = SampleRate::new(48_000).unwrap();
        // Two tones 4 Hz apart, and what lies between them.
        let audio: Vec<f32> = (0..3 * 48_000)
            .map(|n| {
                let turn = std::f32::consts::TAU * n as f32 / 48_000.0;
                1.0e-4 * ((turn * 1_000.0).sin() + (turn * 1_004.0).sin())
            })
            .collect();
        let mut dips = Vec::new();
        for (number, detail) in [Detail::Time, Detail::Usual, Detail::Frequency]
            .into_iter()
            .enumerate()
        {
            assert_eq!(Detail::from_number(number as u32), detail);
            let mut ear = Ear::new(&Reading::FindPsk).unwrap();
            ear.detail = detail;
            ear.push(&audio, rate).unwrap();
            let (levels, hz_per_bin) = ear
                .take()
                .into_iter()
                .rev()
                .find_map(|h| match h {
                    Heard::Line {
                        levels, hz_per_bin, ..
                    } => Some((levels, hz_per_bin)),
                    _ => None,
                })
                .unwrap();
            let at = |hz: f32| levels[(hz / hz_per_bin).round() as usize];
            dips.push(at(1_000.0).min(at(1_004.0)) > at(1_002.0));
            assert!(levels.len() as f32 * hz_per_bin > 3_900.0);
        }
        // The usual look has a bin or two between them.
        assert!(!dips[0] && dips[2], "{dips:?}");
        assert_eq!(Detail::from_number(9), Detail::Usual);
    }

    #[test]
    fn a_gain_reaches_the_decoders_and_not_the_level() {
        let (mut audio, rate) = test_signals().unwrap();
        audio[0] = 1.0;
        let text = |gain: f32| {
            let mut ear = Ear::new(&Reading::FindPsk).unwrap();
            ear.gain = gain;
            ear.push(&audio, rate).unwrap();
            let heard = ear.take();
            let clipped = |h: &Heard| matches!(h, Heard::Level { clipped: true, .. });
            assert!(heard.iter().any(clipped), "the level is that of the input");
            heard.iter().any(|h| matches!(h, Heard::Text { .. }))
        };
        assert!(text(1.0) && text(0.1) && !text(0.0));

        let receiver = Receiver::start(Source::Test, &Reading::FindPsk, |_| {}).unwrap();
        for (db, gain) in [(20.0, 10.0), (-90.0, 0.01), (f32::NAN, 1.0)] {
            receiver.gain(db);
            let now = f32::from_bits(receiver.gain.load(Ordering::Relaxed));
            assert!((now / gain - 1.0).abs() < 1.0e-4, "{db} dB is {now}");
        }
    }

    #[test]
    fn a_chart_comes_by_itself_and_by_hand() {
        let rate = SampleRate::HZ_12K;
        let reading = |text: &str| serde_json::from_str::<Reading>(text).unwrap();
        let mut ear = Ear::new(&reading(r#"{"kind":"fax"}"#)).unwrap();
        let by_hand = reading(r#"{"kind":"fax","order":1,"start":{"ioc":288,"lpm":60}}"#);
        assert!(ear.change(&by_hand).is_err());
        let audio = test_fax(rate);
        // 45 of its 75 seconds of rows.
        for block in audio[..rate.hz() as usize * 80].chunks(600) {
            ear.push_at(block, rate, 0).unwrap();
        }
        let count = |news: &[Heard]| {
            let rows = |h: &&Heard| matches!(h, Heard::ChartRows { .. });
            news.iter().filter(rows).count()
        };
        let news = ear.take();
        let started = |ioc: u32, by_itself: bool| move |h: &Heard| matches!(h, Heard::Chart { ioc: i, phased, .. } if *i == ioc && *phased == by_itself);
        assert!(news.iter().any(started(576, true)));
        assert!((87..=90).contains(&count(&news)), "{}", count(&news));
        let by_hand = reading(r#"{"kind":"fax","order":2,"start":{"ioc":288,"lpm":60}}"#);
        ear.change(&by_hand).unwrap();
        // Said again, it is no order.
        ear.change(&by_hand).unwrap();
        let second = rate.hz() as usize;
        for block in audio[80 * second..84 * second + 600].chunks(600) {
            ear.push_at(block, rate, 0).unwrap();
        }
        ear.change(&reading(r#"{"kind":"fax","order":3}"#)).unwrap();
        let news = ear.take();
        assert!(news.iter().any(started(288, false)));
        let asked = |h: &&Heard| matches!(h, Heard::ChartDone { end: "asked", .. });
        assert_eq!(news.iter().filter(asked).count(), 2);
        assert!(count(&news) >= 1);
    }

    #[test]
    fn a_picture_is_painted_row_by_row() {
        let rate = SampleRate::HZ_12K;
        let mut ear = Ear::new(&serde_json::from_str(r#"{"kind":"pictures"}"#).unwrap()).unwrap();
        // The first of the two test pictures.
        let audio = &test_audio("sstv", rate).unwrap()[..rate.hz() as usize * 39];
        let (mut news, mut at_ms) = (Vec::new(), 1_000_000);
        for block in audio.chunks(600) {
            at_ms += 50;
            ear.push_at(block, rate, at_ms).unwrap();
            news.extend(ear.take());
        }
        let started = news.iter().find_map(|h| match h {
            Heard::Picture {
                picture,
                name,
                width,
                height,
                header,
                started_ms,
                ..
            } => Some((
                *picture,
                name.as_str(),
                *width,
                *height,
                *header,
                *started_ms,
            )),
            _ => None,
        });
        let started = started.unwrap();
        assert_eq!(
            (started.1, started.2, started.3, started.4),
            ("Robot 36", 320, 240, true)
        );
        // The header takes 910 ms.
        assert!((started.5 - 1_000_910).abs() < 60, "{}", started.5);
        let mut rows = 0;
        for heard in &news {
            if let Heard::PictureRows { first, rgb, .. } = heard {
                assert_eq!(*first, rows);
                rows += base64::decode(rgb).unwrap().len() / 960;
            }
        }
        assert_eq!(rows, 240);
        let done = news.iter().any(|h| {
            matches!(h, Heard::PictureDone { picture, rows: 240, rgb, .. }
                if *picture == started.0 && base64::decode(rgb).unwrap().len() == 960 * 240)
        });
        assert!(done);
    }

    #[test]
    fn a_disk_that_fills_up_is_told_and_ends_the_recording() {
        assert_eq!(room(Some(9_000.0), 3_600.0), (None, false));
        assert_eq!(room(Some(1_200.0), 3_600.0), (Some(1_200.0), false));
        assert_eq!(room(Some(0.0), 3_600.0), (Some(0.0), true));
        assert_eq!(room(None, 3_600.0), (None, false));
        let path = std::env::temp_dir().join(format!("fathomdigital-room-{}", std::process::id()));
        let recorder = Recorder::start(&path, SampleRate::HZ_12K, 0).unwrap();
        // This disk says how much it has.
        assert!(recorder.room_s().is_some());
        std::fs::remove_file(&path).unwrap();
    }

    /// What was read in the first period of the test audio of a mode, from noon on.
    fn read_at_noon(id: &str) -> Vec<Message> {
        let rate = SampleRate::HZ_12K;
        let mut audio = test_audio(id, rate).unwrap();
        // The first period only, since they come here faster than the clock.
        if let Some(mode) = ft_mode(id) {
            audio.truncate(mode.period_ms() as usize * 12);
        }
        let mut ear = Ear::new(&Reading::Periods {
            mode: id.into(),
            depth: "normal".into(),
            clock_ms: 0,
            focus_hz: None,
            top_hz: None,
            expect: Expected::default(),
        })
        .unwrap();
        let noon = 20_000 * 86_400_000 + 43_200_000;
        for (n, block) in audio.chunks(600).enumerate() {
            ear.push_at(block, rate, noon + (n as i64 + 1) * 50)
                .unwrap();
        }
        let asked = Instant::now();
        let period = loop {
            ear.push_at(&[], rate, noon + (audio.len() / 12) as i64)
                .unwrap();
            let news = ear.take().into_iter();
            if let Some(period) = news.into_iter().find(|h| matches!(h, Heard::Period { .. })) {
                break period;
            }
            assert!(asked.elapsed() < Duration::from_secs(60));
            thread::sleep(POLL);
        };
        let Heard::Period {
            mode,
            start_ms,
            messages,
            left_out: false,
            early: false,
            ..
        } = period
        else {
            panic!("{period:?}")
        };
        assert_eq!((mode.as_str(), start_ms), (id, noon));
        messages
    }

    #[test]
    fn a_wspr_period_comes_with_its_messages() {
        let messages = read_at_noon("wspr");
        let texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["K1ABC FN31 37", "K1ABD FN31 23", "K1ABC FN31 0"]);
        assert!(messages.iter().all(|m| m.dt_s.abs() < 0.1));
        assert!((messages[1].freq_hz - 1_497.8).abs() < 0.2);
    }

    #[test]
    fn a_minute_comes_with_its_messages() {
        for id in ["jt65-b", "jt9-a", "jt4-c"] {
            let messages = read_at_noon(id);
            let texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(texts, ["CQ K1ABC FN31", "K1ABC K1ABD -12"], "{id}");
            assert!((messages[0].freq_hz - 500.0).abs() < 0.5);
        }
    }

    #[test]
    fn js8_test_signals_are_read() {
        for id in ["js8-normal", "js8-turbo"] {
            let messages = read_at_noon(id);
            let mut texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
            texts.sort_unstable();
            assert_eq!(texts.len(), 3, "{id}: {texts:?}");
            assert_eq!(texts[0], "K1ABC: @ALLCALL CQ CQ CQ FN31");
            assert!(texts[1].starts_with("K1ABD:"));
            assert!(texts[2].starts_with("N0CALL:") && texts[2].ends_with('…'));
        }
    }

    #[test]
    fn each_period_comes_with_its_messages() {
        // The second time by a clock that is 1.4 s fast.
        for (mode, clock_ms) in [(FtMode::ALL[0], 0), (FtMode::ALL[1], -1_400)] {
            let rate = SampleRate::HZ_12K;
            let audio = test_periods(mode, rate).unwrap();
            let reading = |clock_ms| Reading::Periods {
                mode: mode.id().into(),
                depth: "normal".into(),
                clock_ms,
                focus_hz: Some(1_000.0),
                top_hz: None,
                expect: Expected::default(),
            };
            assert!(Ear::new(&reading(60_000)).is_err());
            let mut ear = Ear::new(&reading(clock_ms)).unwrap();
            let noon = 20_000 * 86_400_000 + 43_200_000;
            for (n, block) in audio.chunks(600).enumerate() {
                ear.push_at(block, rate, noon - clock_ms + (n as i64 + 1) * 50)
                    .unwrap();
            }
            let (mut periods, mut early) = (Vec::new(), 0);
            let asked = Instant::now();
            while periods.len() < 2 && asked.elapsed() < Duration::from_secs(60) {
                thread::sleep(POLL);
                let end = noon - clock_ms + 2 * i64::from(mode.period_ms());
                ear.push_at(&[], rate, end).unwrap();
                let news = ear.take().into_iter();
                periods.extend(news.filter(|h| {
                    early += usize::from(matches!(h, Heard::Period { early: true, .. }));
                    matches!(h, Heard::Period { early: false, .. })
                }));
            }
            // FT8 is told twice, and each message keeps its name. The second
            // may be left out here, where both periods come at once.
            let ft8 = mode == FtMode::Ft8;
            assert_eq!(early > 0, ft8);
            let mut ids = Vec::new();
            for (n, period) in periods.iter().enumerate() {
                let Heard::Period {
                    start_ms,
                    messages,
                    left_out,
                    ..
                } = period
                else {
                    unreachable!()
                };
                assert_eq!(*start_ms, noon + n as i64 * i64::from(mode.period_ms()));
                assert!(!left_out);
                let texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
                let expected = [
                    ["CQ K1ABC FN31", "K1ABD K1ABC -12", "CQ N0CALL"],
                    ["CQ TEST K1ABD FN31", "K1ABC K1ABD FN31", "K1ABC K1ABD R-09"],
                ];
                assert_eq!(texts, expected[n], "{}", mode.id());
                assert!(messages.iter().all(|m| m.dt_s.abs() < 0.1));
                assert!(n > 0 || messages.iter().all(|m| m.early == ft8));
                ids.push(messages.iter().map(|m| m.id).collect::<Vec<_>>());
            }
            assert_eq!(ids, [[1, 2, 3], [4, 5, 6]]);
            // Another place to look closer at, or another station there,
            // changes nothing else.
            let mut near = reading(clock_ms).for_call(Some("K1ABC"));
            if let Reading::Periods {
                focus_hz, expect, ..
            } = &mut near
            {
                assert_eq!(expect.mine.as_deref(), Some("K1ABC"));
                expect.other = Some("K1ABD".into());
                *focus_hz = Some(2_000.0);
            }
            ear.change(&near).unwrap();
            assert!(ear.take().is_empty());
            // Nor does looking further up, as far as it goes.
            let up_to = |hz| Reading::Periods {
                mode: mode.id().into(),
                depth: "normal".into(),
                clock_ms,
                focus_hz: None,
                top_hz: Some(hz),
                expect: Expected::default(),
            };
            ear.change(&up_to(9_000.0)).unwrap();
            assert!(ear.take().is_empty());
            assert!(ear.change(&up_to(9_001.0)).is_err());
            let wide = SampleRate::HZ_48K;
            ear.push_at(&vec![0.1; 48_000], wide, noon + 60_000)
                .unwrap();
            let lines = ear.take().into_iter().filter_map(|h| match h {
                Heard::Line {
                    levels, hz_per_bin, ..
                } => Some(levels.len() as f32 * hz_per_bin),
                _ => None,
            });
            let tops: Vec<f32> = lines.collect();
            assert!(!tops.is_empty() && tops.iter().all(|hz| (hz - 9_000.0).abs() < 10.0));
            // Their marks go when something else is read.
            ear.change(&Reading::FindPsk).unwrap();
            let lost: Vec<Heard> = [4, 5, 6].map(|id| Heard::Lost { id }).into();
            assert_eq!(ear.take(), lost);
        }
    }

    #[test]
    fn only_streams_with_audio_are_offered() {
        let dir =
            std::env::temp_dir().join(format!("fathomdigital-streams-{}", std::process::id()));
        assert_eq!(streams_in(&dir, Payload::Audio), []);
        let server = |payload, rate| {
            let offer = StreamOffer::new(payload, rate);
            StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap()
        };
        let audio = server(Payload::Audio, 12_000);
        let iq = server(Payload::Iq, 48_000);
        let _wide = fathom_stream::name_stream(&dir, "Wide", "FathomSDR", &iq).unwrap();
        let one = fathom_stream::name_stream(&dir, "20 m", "FathomSDR", &audio).unwrap();
        let offered = AudioStream {
            name: "20 m".into(),
            from: "FathomSDR".into(),
            rate_hz: 12_000,
        };
        assert_eq!(streams_in(&dir, Payload::Audio), [offered]);
        drop(one);
        assert_eq!(streams_in(&dir, Payload::Audio), []);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_that_does_not_run_is_a_problem_and_nothing_else_is_opened() {
        let source: Source =
            serde_json::from_str(r#"{"kind":"named","name":"no such stream here"}"#).unwrap();
        let (to, heard) = mpsc::channel();
        let _receiver = Receiver::start(source, &Reading::FindPsk, move |h| {
            let _ = to.send(h);
        })
        .unwrap();
        let first = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(first, Heard::Ended { why: Some(_) }), "{first:?}");
    }

    #[test]
    fn a_stream_is_received_until_the_receiver_is_dropped() {
        let offer = StreamOffer::new(Payload::Audio, 12_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let source = Source::Stream {
            addr: server.local_addr(),
        };
        let (to, heard) = mpsc::channel();
        let receiver = Receiver::start(source, &Reading::FindPsk, move |h| {
            let _ = to.send(h);
        })
        .unwrap();
        assert!(server.wait_for_clients(1, Duration::from_secs(5)));
        let (samples, _) = test_signals().unwrap();
        for (n, values) in samples.chunks(1200).enumerate() {
            let block = Block {
                epoch: 1,
                start_sample: n as u64 * 1200,
                center_hz: None,
                utc_ns: None,
                gain_db: None,
                clipped: 0,
                discontinuity: n == 0,
                payload: Payload::Audio,
                values: values.to_vec(),
            };
            server.publish(block).unwrap();
            thread::sleep(Duration::from_millis(3));
        }
        // The quiet stream stays open, and dropping still ends it at once.
        let asked = Instant::now();
        drop(receiver);
        assert!(asked.elapsed() < Duration::from_secs(2));
        let all: Vec<Heard> = heard.iter().collect();
        assert!(matches!(
            all[0],
            Heard::Started {
                rate_hz: 12_000,
                ..
            }
        ));
        assert_eq!(all.last(), Some(&Heard::Ended { why: None }));
        assert!(all.iter().any(|h| matches!(h, Heard::Signal { .. })));

        let away = Source::Stream {
            addr: "192.0.2.1:7312".parse().unwrap(),
        };
        let (to, heard) = mpsc::channel();
        let _receiver = Receiver::start(away, &Reading::FindPsk, move |h| {
            let _ = to.send(h);
        });
        let first = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(first, Heard::Ended { why: Some(why) } if why.contains("not on this")));
    }

    #[test]
    fn a_stream_that_goes_away_is_picked_up_again_every_time() {
        let dir = std::env::temp_dir().join(format!("fathom-again-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bind = |addr: SocketAddr| {
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                let offer = StreamOffer::new(Payload::Audio, 12_000);
                match StreamServer::bind(addr, vec![offer]) {
                    Ok(server) => return server,
                    Err(e) => assert!(Instant::now() < until, "{e}"),
                }
                thread::sleep(Duration::from_millis(50));
            }
        };
        let mut server = bind("127.0.0.1:0".parse().unwrap());
        let addr = server.local_addr();
        let (to, heard) = mpsc::channel();
        let receiver = Receiver::start(Source::Stream { addr }, &Reading::FindPsk, move |h| {
            let _ = to.send(h);
        })
        .unwrap();
        let next = |wanted: fn(&Heard) -> bool| loop {
            let one = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(!matches!(one, Heard::Ended { .. }), "{one:?}");
            if wanted(&one) {
                return one;
            }
        };
        let path = dir.join("one.wav");
        receiver.record(path.clone(), Duration::from_secs(60), None);
        for round in 0..3 {
            next(|h| matches!(h, Heard::Started { .. }));
            for n in 0..5 {
                let block = Block {
                    epoch: 1,
                    start_sample: n * 1200,
                    center_hz: None,
                    utc_ns: None,
                    gain_db: None,
                    clipped: 0,
                    discontinuity: n == 0,
                    payload: Payload::Audio,
                    values: vec![0.0; 1200],
                };
                server.publish(block).unwrap();
            }
            next(|h| matches!(h, Heard::Line { .. }));
            drop(server);
            // The recording is closed once, and none begins by itself.
            if round == 0 {
                let end = next(|h| matches!(h, Heard::Recorded { .. } | Heard::Away { .. }));
                assert!(
                    matches!(end, Heard::Recorded { why: Some(why), .. } if why.contains("went away"))
                );
                assert!(Recording::open(&path).unwrap().seconds() > 0.0);
            }
            let away = next(|h| matches!(h, Heard::Away { .. } | Heard::Recorded { .. }));
            assert!(matches!(away, Heard::Away { .. }), "{away:?}");
            server = bind(addr);
        }
        drop(server);
        // Waiting does not hold up the end.
        let asked = Instant::now();
        drop(receiver);
        assert!(asked.elapsed() < Duration::from_secs(2));
        assert_eq!(heard.iter().last(), Some(Heard::Ended { why: None }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_page_can_ask_for_every_reading() {
        for text in [
            r#"{"kind":"find_psk"}"#,
            r#"{"kind":"find_rtty"}"#,
            r#"{"kind":"letters","center_hz":980}"#,
            r#"{"kind":"find_tones","reverse":true}"#,
            r#"{"kind":"packet","mode":"packet-1200"}"#,
            r#"{"kind":"periods","mode":"ft4","depth":"fast"}"#,
            r#"{"kind":"one","mode":"rtty-45","center_hz":2210,"shift_hz":170}"#,
        ] {
            Ear::new(&serde_json::from_str(text).unwrap()).unwrap();
        }
        let source: Source = serde_json::from_str(r#"{"kind":"device","name":null}"#).unwrap();
        assert_eq!(source, Source::Device { name: None });
    }
}
