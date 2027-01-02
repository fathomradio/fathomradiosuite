//! Record what is received while a pass is followed.
//!
//! The sound comes from a receive stream on this computer, such as a software
//! radio's, or from the input that the radio's receive audio is connected to.
//! Nothing here opens an output or the station's transmit audio. While the
//! station transmits the file gets silence, so its times stay right and the
//! operator's own voice stays out.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_audio::SpscRing;
use fathom_stream::{Block, Event, Payload, StreamClient, StreamRequest};
use serde::Serialize;

use crate::noise::{Holds, Listener};
use crate::stamp;

/// A file that something killed can be read up to this long before, seconds.
const SAFE_EVERY_S: u64 = 2;
/// A longer hole than this is not filled: the source was away.
const LONGEST_HOLE_S: u64 = 600;
/// Sound is written this much later than it is heard, seconds. The station
/// asks the radio only every half second whether it transmits, so what is
/// held can still be silenced when the answer comes.
const HELD_S: f64 = 1.5;
/// What a source may run at, samples each second.
const RATES: std::ops::RangeInclusive<u32> = 4_000..=192_000;

/// The folder in the recordings folder for those with only noise.
pub const ASIDE: &str = "noise-only";

/// Where the sound comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A receive stream on this computer.
    Stream(SocketAddr),
    /// A sound input, as [`inputs`] names it. None is the usual one.
    Input(Option<String>),
}

/// A recording that the operator asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub folder: PathBuf,
    pub source: Source,
    /// Leave out what is heard while the station transmits.
    pub mute_keyed: bool,
    /// What reads this signal, for the notes beside the file.
    pub decoder: String,
    /// Put a recording of nothing but noise into [`ASIDE`].
    pub noise_aside: bool,
    /// The list of recordings that the suite's apps share. None keeps this one off it.
    pub library: Option<PathBuf>,
}

/// How the recording stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    /// The file's name in the recordings folder.
    pub file: String,
    pub seconds: f64,
    /// Silence put in while the station transmitted, seconds.
    pub muted_s: f64,
    /// Silence put in for sound that never arrived, seconds.
    pub lost_s: f64,
    /// What it holds, once it is over: `noise`, `silence` or `something`.
    /// Empty when that is not judged, as in modes other than FM.
    pub holds: &'static str,
    /// It goes on.
    pub running: bool,
    /// Why it ended early or never began.
    pub error: String,
}

/// What the notes beside a recording say. No place and no callsign.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notes {
    pub satellite: String,
    pub catalog_id: u64,
    pub downlink_hz: Option<f64>,
    pub mode: Option<String>,
    pub decoder: String,
    /// UTC of the first sample, by this computer's clock.
    pub began: String,
    pub sample_rate: u32,
    pub recording: Recorded,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    keyed: AtomicBool,
    /// The radio says that it transmits, whoever keyed it.
    radio_keyed: AtomicBool,
    stands: Mutex<Recorded>,
    /// Ends a read that waits for a quiet stream.
    closer: Mutex<Option<Box<dyn Fn() + Send>>>,
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A recording under way. Drop ends it and closes the file.
pub(crate) struct Recorder {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Recorder {
    pub(crate) fn start(wanted: Recording, notes: Notes, utc: f64) -> Self {
        let shared = Arc::new(Shared::default());
        lock(&shared.stands).running = true;
        let inside = Arc::clone(&shared);
        let thread = thread::spawn(move || {
            let result = record(&wanted, notes.clone(), utc, &inside);
            let done = {
                let mut stands = lock(&inside.stands);
                stands.running = false;
                if let Err(why) = result {
                    stands.error = why;
                }
                stands.clone()
            };
            list(&wanted, notes, utc, &done);
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    pub(crate) fn keyed(&self, keyed: bool) {
        self.shared.keyed.store(keyed, Ordering::SeqCst);
    }

    pub(crate) fn radio_keyed(&self, keyed: bool) {
        self.shared.radio_keyed.store(keyed, Ordering::SeqCst);
    }

    pub(crate) fn stands(&self) -> Recorded {
        lock(&self.shared.stands).clone()
    }

    /// End it and wait until the file is closed.
    pub(crate) fn finish(&mut self) -> Recorded {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(close) = lock(&self.shared.closer).as_ref() {
            close();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.stands()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Put a recording that holds something on the shared list.
fn list(wanted: &Recording, notes: Notes, utc: f64, done: &Recorded) {
    let Some(library) = &wanted.library else {
        return;
    };
    if done.file.is_empty() || done.seconds <= 0.0 || done.holds == Holds::Noise.word() {
        return;
    }
    let kind = fathom_recordings::Kind::Audio;
    let mut entry = fathom_recordings::Recording::new(&wanted.folder.join(&done.file), kind);
    entry.from = "FathomSatellite".into();
    entry.start_ms = (utc * 1000.0) as i64;
    entry.seconds = done.seconds;
    entry.freq_hz = notes.downlink_hz.filter(|hz| *hz > 0.0).map(|hz| hz as u64);
    entry.mode = notes.mode.unwrap_or_default();
    entry.note = notes.satellite;
    if let Err(e) = fathom_recordings::add(library, &entry) {
        eprintln!("The recording is not on the shared list: {e}.");
    }
}

/// This computer's sound inputs: what opens each, and what to call it.
///
/// # Errors
///
/// They cannot be listed.
pub fn inputs() -> Result<Vec<(String, String)>, String> {
    let devices = fathom_audio::device::input_devices().map_err(|e| e.to_string())?;
    Ok(devices.into_iter().map(|d| (d.id, d.label)).collect())
}

fn record(wanted: &Recording, mut notes: Notes, utc: f64, shared: &Shared) -> Result<(), String> {
    match &wanted.source {
        Source::Stream(at) => {
            let request = StreamRequest::new("fathomsatellite", Payload::Audio);
            let mut stream = StreamClient::connect(*at, &request, Duration::from_secs(3))
                .map_err(|e| format!("No sound from {at}: {e}."))?;
            *lock(&shared.closer) = stream.closer().ok().map(|c| Box::new(c) as _);
            notes.sample_rate = stream.agreement().sample_rate;
            let mut tape = Tape::begin(wanted, notes, utc, shared)?;
            let mut order = Order {
                rate: f64::from(stream.agreement().sample_rate),
                next: None,
                dropped: 0,
            };
            let why = loop {
                if shared.stop.load(Ordering::SeqCst) {
                    break None;
                }
                match stream.next_event() {
                    Ok(Some(Event::Block(block))) => {
                        tape.hole(order.take(&block))?;
                        tape.sound(&block.values)?;
                    }
                    Ok(Some(Event::Gap { samples, .. })) => order.dropped += samples,
                    Ok(Some(Event::Ended(why))) => break Some(format!("The stream ended: {why}.")),
                    Ok(None) => break Some("The stream ended.".into()),
                    Err(e) => break Some(format!("The stream was lost: {e}.")),
                }
            };
            tape.end()?;
            // A read that `finish` closed is no fault.
            why.filter(|_| !shared.stop.load(Ordering::SeqCst))
                .map_or(Ok(()), Err)
        }
        Source::Input(name) => {
            let ring = Arc::new(SpscRing::new(192_000 * 2));
            let input = fathom_audio::device::open_input(name.as_deref(), Arc::clone(&ring))
                .map_err(|e| format!("The sound input did not open: {e}."))?;
            notes.sample_rate = input.format().sample_rate_hz;
            let mut tape = Tape::begin(wanted, notes, utc, shared)?;
            let mut watch = input.health().watch(Duration::from_secs(5));
            let mut heard = vec![0.0; 16_384];
            let mut dropped = 0;
            let why = loop {
                let stopping = shared.stop.load(Ordering::SeqCst);
                loop {
                    let n = ring.pop_slice(&mut heard);
                    if n == 0 {
                        break;
                    }
                    tape.sound(&heard[..n])?;
                }
                let now = input.dropped();
                tape.hole(now - dropped)?;
                dropped = now;
                if stopping {
                    break None;
                }
                if let Some(why) = input.fault() {
                    break Some(format!("The sound input was lost: {why}."));
                }
                if watch.poll().is_some() {
                    break Some("The sound input stopped giving sound.".into());
                }
                thread::sleep(Duration::from_millis(40));
            };
            tape.end()?;
            why.map_or(Ok(()), Err)
        }
    }
}

/// What is missing between the blocks of a stream.
struct Order {
    rate: f64,
    /// Epoch and number of the sample that comes next, and its UTC in ns.
    next: Option<(u64, u64, Option<i64>)>,
    /// Samples that did not reach this client.
    dropped: u64,
}

impl Order {
    /// How many samples are missing before this block.
    fn take(&mut self, block: &Block) -> u64 {
        let dropped = std::mem::take(&mut self.dropped);
        let hole = match self.next {
            None => 0,
            // The numbers count what this client lost.
            Some((epoch, next, _)) if epoch == block.epoch => {
                block.start_sample.saturating_sub(next)
            }
            // The source began anew, such as after it lost samples itself.
            Some((_, _, next)) => match (next, block.utc_ns) {
                (Some(next), Some(at)) => {
                    ((at.saturating_sub(next)) as f64 / 1e9 * self.rate).round() as u64
                }
                _ => dropped,
            },
        };
        let n = block.samples() as u64;
        let long = (n as f64 / self.rate * 1e9).round() as i64;
        let end = block.utc_ns.map(|at| at.saturating_add(long));
        self.next = Some((block.epoch, block.start_sample + n, end));
        hole
    }
}

/// The file, the notes beside it, and what the page is told.
struct Tape<'a> {
    wav: Wav,
    path: PathBuf,
    notes: Notes,
    mute: bool,
    /// Only an FM receiver gives steady noise without a signal.
    listener: Option<Listener>,
    aside: bool,
    /// What waits to be written, and whether it is to be silence.
    held: VecDeque<(f32, bool)>,
    shared: &'a Shared,
    muted: u64,
    lost: u64,
    saved: Instant,
}

impl<'a> Tape<'a> {
    fn begin(
        wanted: &Recording,
        mut notes: Notes,
        utc: f64,
        shared: &'a Shared,
    ) -> Result<Self, String> {
        if !RATES.contains(&notes.sample_rate) {
            return Err(format!(
                "Sound at {} samples a second cannot be recorded.",
                notes.sample_rate
            ));
        }
        let told = |e: std::io::Error| format!("{}: {e}.", wanted.folder.display());
        std::fs::create_dir_all(&wanted.folder).map_err(told)?;
        let (day, time) = stamp(utc.floor() as i64);
        notes.began = format!("{day}T{time}Z");
        let (path, file) =
            new_file(&wanted.folder, &file_name(&notes.satellite, &notes.began)).map_err(told)?;
        let wav = Wav::new(file, notes.sample_rate).map_err(told)?;
        lock(&shared.stands).file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tape = Self {
            wav,
            path,
            listener: is_fm(&notes)
                .then(|| Listener::new(notes.sample_rate))
                .flatten(),
            aside: wanted.noise_aside,
            held: VecDeque::new(),
            notes,
            mute: wanted.mute_keyed,
            shared,
            muted: 0,
            lost: 0,
            saved: Instant::now(),
        };
        tape.note()?;
        Ok(tape)
    }

    fn sound(&mut self, values: &[f32]) -> Result<(), String> {
        let by_hand = self.mute && self.shared.radio_keyed.load(Ordering::SeqCst);
        if by_hand {
            // It began before the answer came.
            self.held.iter_mut().for_each(|(_, silent)| *silent = true);
        }
        let silent = by_hand || self.mute && self.shared.keyed.load(Ordering::SeqCst);
        self.held.extend(values.iter().map(|v| (*v, silent)));
        let keep = if self.mute {
            (HELD_S * f64::from(self.notes.sample_rate)) as usize
        } else {
            0
        };
        self.write(keep)?;
        self.tell();
        Ok(())
    }

    /// How long it is by now, with what still waits.
    fn tell(&self) {
        let rate = f64::from(self.notes.sample_rate);
        let silent = self.held.iter().filter(|(_, silent)| *silent).count();
        let mut stands = lock(&self.shared.stands);
        stands.seconds = (self.wav.samples + self.held.len() as u64) as f64 / rate;
        stands.muted_s = (self.muted + silent as u64) as f64 / rate;
        stands.lost_s = self.lost as f64 / rate;
    }

    /// Write all but the newest `keep` samples that wait.
    fn write(&mut self, keep: usize) -> Result<(), String> {
        while self.held.len() > keep {
            let silent = self.held[0].1;
            let n = self.held.len() - keep;
            let n = self
                .held
                .iter()
                .take(n)
                .take_while(|(_, s)| *s == silent)
                .count();
            let mut run: Vec<f32> = self.held.drain(..n).map(|(v, _)| v).collect();
            if silent {
                self.muted += n as u64;
                self.skip();
                run.fill(0.0);
            } else if let Some(listener) = &mut self.listener {
                listener.hear(&run);
            }
            self.put(run.into_iter())?;
        }
        Ok(())
    }

    fn skip(&mut self) {
        if let Some(listener) = &mut self.listener {
            listener.hole();
        }
    }

    fn hole(&mut self, samples: u64) -> Result<(), String> {
        if samples == 0 {
            return Ok(());
        }
        self.write(0)?;
        self.skip();
        let n = samples.min(LONGEST_HOLE_S * u64::from(self.notes.sample_rate));
        self.lost += n;
        self.put(std::iter::repeat_n(0.0, n as usize))
    }

    fn put(&mut self, values: impl Iterator<Item = f32>) -> Result<(), String> {
        let full =
            |e: std::io::Error| format!("The recording ended, because it cannot be written: {e}.");
        self.wav.write(values).map_err(full)?;
        if self.saved.elapsed().as_secs() >= SAFE_EVERY_S {
            self.saved = Instant::now();
            self.wav.save().map_err(full)?;
        }
        self.tell();
        Ok(())
    }

    fn note(&self) -> Result<(), String> {
        write_notes(&self.path, &self.notes, self.shared)
    }

    fn end(mut self) -> Result<(), String> {
        self.write(0)?;
        self.wav
            .save()
            .map_err(|e| format!("The end of the recording could not be written: {e}."))?;
        let holds = self.listener.take().map_or(Holds::Unknown, |l| l.holds());
        {
            let mut stands = lock(&self.shared.stands);
            stands.running = false;
            stands.holds = holds.word();
        }
        self.note()?;
        if holds != Holds::Noise || !self.aside {
            return Ok(());
        }
        // Closed first, because some systems do not move an open file.
        let Self {
            wav,
            path,
            notes,
            shared,
            ..
        } = self;
        drop(wav);
        let moved = put_aside(&path)
            .map_err(|e| format!("It holds only noise, but could not be put aside: {e}."))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        lock(&shared.stands).file = format!("{ASIDE}/{name}");
        write_notes(&moved, &notes, shared)
    }
}

/// The notes beside a recording, as it stands.
fn write_notes(path: &Path, notes: &Notes, shared: &Shared) -> Result<(), String> {
    let mut notes = notes.clone();
    notes.recording = lock(&shared.stands).clone();
    let beside = path.with_extension("json");
    let text = serde_json::to_vec_pretty(&notes).map_err(|e| e.to_string())?;
    std::fs::write(&beside, text).map_err(|e| format!("{}: {e}.", beside.display()))
}

/// Move a recording and its notes. Nothing that is there is replaced.
fn put_aside(path: &Path) -> std::io::Result<PathBuf> {
    let folder = path.with_file_name(ASIDE);
    std::fs::create_dir_all(&folder)?;
    let to = folder.join(path.file_name().unwrap_or_default());
    let (notes, notes_to) = (path.with_extension("json"), to.with_extension("json"));
    if to.exists() || notes_to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(path, &to)?;
    // Both or none.
    if let Err(e) = std::fs::rename(&notes, &notes_to) {
        std::fs::rename(&to, path)?;
        return Err(e);
    }
    Ok(to)
}

fn is_fm(notes: &Notes) -> bool {
    matches!(notes.mode.as_deref(), Some("FM" | "PKTFM"))
}

/// `TEST-1-20080921T230000Z`, with nothing that a file system could mind.
fn file_name(satellite: &str, began: &str) -> String {
    let name: String = satellite
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let words: Vec<&str> = name.split('-').filter(|w| !w.is_empty()).collect();
    format!("{}-{began}", words.join("-"))
}

/// A file that was not there before.
fn new_file(folder: &Path, name: &str) -> std::io::Result<(PathBuf, File)> {
    let mut n = 1;
    loop {
        let more = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = folder.join(format!("{name}{more}.wav"));
        match File::create_new(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            other => return other.map(|file| (path, file)),
        }
    }
}

/// One channel of 16 bits. The sizes in its header are right after every
/// [`Wav::save`].
struct Wav {
    out: BufWriter<File>,
    samples: u64,
}

impl Wav {
    fn new(file: File, rate: u32) -> std::io::Result<Self> {
        let mut out = BufWriter::new(file);
        out.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        out.write_all(&16u32.to_le_bytes())?;
        // PCM, one channel.
        out.write_all(&1u16.to_le_bytes())?;
        out.write_all(&1u16.to_le_bytes())?;
        out.write_all(&rate.to_le_bytes())?;
        out.write_all(&(rate * 2).to_le_bytes())?;
        out.write_all(&2u16.to_le_bytes())?;
        out.write_all(&16u16.to_le_bytes())?;
        out.write_all(b"data\0\0\0\0")?;
        let mut wav = Self { out, samples: 0 };
        wav.save()?;
        Ok(wav)
    }

    fn write(&mut self, values: impl Iterator<Item = f32>) -> std::io::Result<()> {
        for value in values {
            // A value that is not a number is silence.
            let value = (value.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
            self.out.write_all(&value.to_le_bytes())?;
            self.samples += 1;
        }
        Ok(())
    }

    fn save(&mut self) -> std::io::Result<()> {
        let bytes = u32::try_from(self.samples * 2)
            .ok()
            .and_then(|b| b.checked_add(36))
            .ok_or_else(|| std::io::Error::other("the file is full"))?;
        self.out.flush()?;
        let file = self.out.get_mut();
        file.seek(SeekFrom::Start(4))?;
        file.write_all(&bytes.to_le_bytes())?;
        file.seek(SeekFrom::Start(40))?;
        file.write_all(&(bytes - 36).to_le_bytes())?;
        file.seek(SeekFrom::End(0)).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_stream::{StreamOffer, StreamServer};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fsat-rec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn notes() -> Notes {
        Notes {
            satellite: "ISS (ZARYA)".into(),
            catalog_id: 25_544,
            downlink_hz: Some(145_800_000.0),
            mode: Some("FM".into()),
            decoder: "SSTV".into(),
            began: String::new(),
            sample_rate: 0,
            recording: Recorded::default(),
        }
    }

    fn block(start_sample: u64, value: f32) -> Block {
        Block {
            epoch: 1,
            start_sample,
            center_hz: None,
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Audio,
            values: vec![value; 800],
        }
    }

    fn wait(what: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !what() {
            assert!(Instant::now() < end, "it never happened");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn samples(path: &Path) -> Vec<i16> {
        let bytes = std::fs::read(path).unwrap();
        let size = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((size(4) + 8, size(40) + 44), (bytes.len(), bytes.len()));
        bytes[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect()
    }

    #[test]
    fn a_stream_is_recorded_with_silence_while_the_station_transmits() {
        let dir = folder("stream");
        let offer = StreamOffer::new(Payload::Audio, 8_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let wanted = Recording {
            folder: dir.clone(),
            source: Source::Stream(server.local_addr()),
            mute_keyed: true,
            decoder: "SSTV".into(),
            noise_aside: false,
            library: Some(dir.join("list")),
        };
        let mut tape = Recorder::start(wanted.clone(), notes(), 1_222_038_000.0);
        assert!(server.wait_for_clients(1, Duration::from_secs(3)));
        server.publish(block(0, 0.5)).unwrap();
        wait(|| tape.stands().seconds > 0.09);
        tape.keyed(true);
        server.publish(block(800, 0.5)).unwrap();
        wait(|| tape.stands().muted_s > 0.09);
        tape.keyed(false);
        server.publish(block(1_600, f32::NAN)).unwrap();
        wait(|| tape.stands().seconds > 0.29);
        // The stream is quiet now, and the end does not wait for it.
        let done = tape.finish();
        assert_eq!(done.error, "");
        assert!(!done.running);
        assert_eq!(done.file, "ISS-ZARYA-20080921T230000Z.wav");
        let sound = samples(&dir.join(&done.file));
        assert_eq!(sound.len(), 2_400);
        assert!(sound[..800].iter().all(|s| *s == 16_384));
        assert!(sound[800..].iter().all(|s| *s == 0));
        let beside = dir.join("ISS-ZARYA-20080921T230000Z.json");
        let said: serde_json::Value =
            serde_json::from_slice(&std::fs::read(beside).unwrap()).unwrap();
        assert_eq!(said["sampleRate"], 8_000);
        assert_eq!(said["decoder"], "SSTV");
        assert_eq!(said["recording"]["running"], false);
        assert_eq!(said["recording"]["mutedS"], 0.1);

        // It is on the list that the apps share.
        let kept = fathom_recordings::list(&dir.join("list")).unwrap();
        assert_eq!(kept.len(), 1);
        let kept = &kept[0].recording;
        assert_eq!(
            (&*kept.note, kept.start_ms),
            ("ISS (ZARYA)", 1_222_038_000_000)
        );
        assert!(kept.file.ends_with(&done.file) && kept.seconds > 0.29);

        // Another at the same second does not replace it, and a source that
        // goes away is told.
        let mut again = Recorder::start(wanted, notes(), 1_222_038_000.0);
        wait(|| server.clients().len() == 1 && !again.stands().file.is_empty());
        server.publish(block(0, 0.1)).unwrap();
        wait(|| again.stands().seconds > 0.09);
        server.end("the radio is off");
        wait(|| !again.stands().running);
        let done = again.finish();
        assert_eq!(done.file, "ISS-ZARYA-20080921T230000Z-2.wav");
        assert!(done.error.contains("the radio is off"), "{}", done.error);
        assert_eq!(samples(&dir.join(&done.file)).len(), 800);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_key_at_the_radio_is_silenced_although_the_news_is_late() {
        let dir = folder("late");
        let shared = Shared::default();
        let mut wanted = Recording {
            folder: dir.clone(),
            source: Source::Input(None),
            mute_keyed: true,
            decoder: String::new(),
            noise_aside: false,
            library: None,
        };
        let notes = || Notes {
            sample_rate: 8_000,
            ..notes()
        };
        let second = [0.5; 8_000];
        let keyed = |on| shared.radio_keyed.store(on, Ordering::SeqCst);
        let loud = |file: &str| {
            let sound = samples(&dir.join(file));
            let loud = sound.iter().filter(|s| **s != 0).count();
            (sound.len(), sound.iter().position(|s| *s == 0), loud)
        };
        let mut tape = Tape::begin(&wanted, notes(), 0.0, &shared).unwrap();
        for _ in 0..3 {
            tape.sound(&second).unwrap();
        }
        // The operator began to speak in the third second.
        keyed(true);
        tape.sound(&second).unwrap();
        keyed(false);
        tape.sound(&second).unwrap();
        // What waits is in the length, although it is not in the file yet.
        let stands = lock(&shared.stands).clone();
        assert_eq!((stands.seconds, stands.muted_s), (5.0, 2.5));
        tape.end().unwrap();
        let stands = lock(&shared.stands).clone();
        assert_eq!((stands.seconds, stands.muted_s), (5.0, 2.5));
        assert_eq!(loud(&stands.file), (40_000, Some(12_000), 20_000));

        // Someone who wants to keep it has nothing held back.
        wanted.mute_keyed = false;
        keyed(true);
        let mut tape = Tape::begin(&wanted, notes(), 60.0, &shared).unwrap();
        tape.sound(&second).unwrap();
        assert!(tape.held.is_empty());
        tape.end().unwrap();
        let file = lock(&shared.stands).file.clone();
        assert_eq!(loud(&file), (8_000, None, 8_000));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_a_stream_lost_is_counted_once() {
        let at = |epoch: u64, start: u64, ms: i64| Block {
            epoch,
            utc_ns: Some(1_222_038_000_000_000_000 + ms * 1_000_000),
            ..block(start, 0.0)
        };
        let mut order = Order {
            rate: 8_000.0,
            next: None,
            dropped: 5,
        };
        assert_eq!(order.take(&at(1, 800, 0)), 0);
        assert_eq!(order.take(&at(1, 1_600, 100)), 0);
        // The stream says it, and the numbers do.
        order.dropped = 800;
        assert_eq!(order.take(&at(1, 3_200, 300)), 800);
        // The source lost 50 ms and counts on without them.
        assert_eq!(order.take(&at(2, 4_000, 450)), 400);
        // Its clock was set back a little.
        assert_eq!(order.take(&at(3, 4_800, 540)), 0);
        // Without times there is only what the stream says.
        order.dropped = 7;
        assert_eq!(order.take(&block(0, 0.0)), 7);
    }

    #[test]
    fn a_source_that_is_not_there_leaves_no_file() {
        let dir = folder("none");
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = closed.local_addr().unwrap();
        drop(closed);
        let wanted = Recording {
            folder: dir.clone(),
            source: Source::Stream(at),
            mute_keyed: true,
            decoder: String::new(),
            noise_aside: false,
            library: None,
        };
        let tape = Recorder::start(wanted, notes(), 0.0);
        wait(|| !tape.stands().running);
        assert!(tape.stands().error.starts_with("No sound from"));
        assert!(!dir.exists());
    }

    #[test]
    fn a_hole_is_as_long_as_what_was_lost() {
        let dir = folder("hole");
        let shared = Shared::default();
        let wanted = Recording {
            folder: dir.clone(),
            source: Source::Input(None),
            mute_keyed: false,
            decoder: String::new(),
            noise_aside: false,
            library: None,
        };
        let at = |rate| Notes {
            sample_rate: rate,
            ..notes()
        };
        assert!(Tape::begin(&wanted, at(1), 0.0, &shared).is_err());
        let mut tape = Tape::begin(&wanted, at(8_000), 0.0, &shared).unwrap();
        // Without muting a keyed station is recorded like any other time.
        shared.keyed.store(true, Ordering::SeqCst);
        tape.sound(&[1.0; 8]).unwrap();
        tape.hole(80).unwrap();
        tape.sound(&[-1.0; 8]).unwrap();
        tape.end().unwrap();
        let sound = samples(&dir.join(&lock(&shared.stands).file));
        assert_eq!(
            (sound[0], sound[8], sound[87], sound[88]),
            (32_767, 0, 0, -32_767)
        );
        assert_eq!(sound.len(), 96);
        assert!((lock(&shared.stands).lost_s - 0.01).abs() < 1e-9);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_noise_is_put_aside_when_that_is_wanted() {
        let mut seed = 1u64;
        let mut noise: Vec<f32> = (0..40 * 8_000)
            .map(|_| {
                // Twelve flat values make a Gaussian one.
                (0..12)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        (seed >> 40) as f32 / (1u32 << 24) as f32 - 0.5
                    })
                    .sum::<f32>()
                    * 0.1
            })
            .collect();
        let dir = folder("aside");
        let end = |name: &str, mode: &str, aside: bool, sound: &[f32]| {
            let shared = Shared::default();
            let wanted = Recording {
                folder: dir.clone(),
                source: Source::Input(None),
                mute_keyed: true,
                decoder: String::new(),
                noise_aside: aside,
                library: None,
            };
            let notes = Notes {
                satellite: name.into(),
                mode: Some(mode.into()),
                sample_rate: 8_000,
                ..notes()
            };
            let mut tape = Tape::begin(&wanted, notes, 0.0, &shared).unwrap();
            tape.sound(sound).unwrap();
            // What the operator sends is not a signal of the satellite's.
            shared.keyed.store(true, Ordering::SeqCst);
            tape.sound(&[0.9; 800]).unwrap();
            let ended = tape.end();
            let stands = lock(&shared.stands).clone();
            let beside = dir.join(&stands.file).with_extension("json");
            let said: serde_json::Value =
                serde_json::from_slice(&std::fs::read(beside).unwrap()).unwrap();
            assert_eq!(said["recording"]["file"], stands.file);
            assert_eq!(said["recording"]["holds"], stands.holds);
            assert_eq!(samples(&dir.join(&stands.file)).len(), sound.len() + 800);
            (stands.file, stands.holds, ended)
        };
        let at = "19700101T000000Z.wav";
        let kept = end("A", "FM", false, &noise);
        assert_eq!(kept, (format!("A-{at}"), "noise", Ok(())));
        let moved = end("B", "FM", true, &noise);
        assert_eq!(moved, (format!("noise-only/B-{at}"), "noise", Ok(())));
        assert!(!dir.join(format!("B-{at}")).exists());
        // One of that name is there already, so both stay.
        let (file, _, ended) = end("B", "FM", true, &noise);
        assert_eq!(file, format!("B-{at}"));
        assert!(ended.unwrap_err().contains("could not be put aside"));
        // In a sideband mode nothing is claimed.
        assert_eq!(end("C", "USB", true, &noise).1, "");
        noise[80_000..90_000].iter_mut().for_each(|v| *v *= 0.5);
        let heard = end("D", "FM", true, &noise);
        assert_eq!(heard, (format!("D-{at}"), "something", Ok(())));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
