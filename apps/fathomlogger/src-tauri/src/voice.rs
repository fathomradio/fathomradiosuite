//! Listening to the radio, hearing the last minutes again, keeping a piece of
//! them with a contact, and an operator's own microphone and messages.
//!
//! It only receives and plays to the operator. Nothing here can key a radio:
//! this module knows neither the station nor a radio, and it does not play
//! into the sound card it listens to, since a radio with VOX would send that.
//! The recorded messages are files. The station owner's side plays them.
//!
//! Everything starts off. The last minutes are only in memory. What is kept
//! stays on this computer: no backup, shared log or upload has it.

use fathomlogger_ipc::VoxArm;
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fathom_audio::SpscRing;
use serde::{Deserialize, Serialize};

use crate::sound::{self, Convert, Level, Profile, RATE};

/// The longest message or microphone check.
const LONGEST_TAKE_S: usize = 60;
/// Room for sound between the device and this thread.
const RING: usize = 1 << 17;
/// How long before a device that failed is opened again.
const AGAIN: Duration = Duration::from_secs(3);
const LONGEST_READING: Duration = Duration::from_secs(600);
const MAX_TEXT: u64 = 20_000;
const MOST_CLIPS: usize = 2_000;

/// What the operator chose. Kept in a file beside the logbook.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub on: bool,
    /// The sound card the radio's receiver is on.
    pub radio: String,
    /// The operator's own speaker.
    pub speaker: String,
    /// Play the radio on the speaker as it comes.
    pub monitor: bool,
    /// How much is remembered, 1 to 10.
    pub minutes: u32,
    /// Keep the sound of each contact logged while listening.
    pub with_contacts: bool,
    /// Days a recording stays. 0 keeps it until it is deleted.
    pub keep_days: u32,
    /// A program of the operator's that writes down what a recording says.
    pub reader: Option<PathBuf>,
    /// The speech model for it, when the program takes one.
    pub model: Option<PathBuf>,
    /// By operator call.
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: false,
            radio: String::new(),
            speaker: String::new(),
            monitor: false,
            minutes: 5,
            with_contacts: false,
            keep_days: 30,
            reader: None,
            model: None,
            profiles: BTreeMap::new(),
        }
    }
}

/// The part the page may set. Programs come only from the file dialog.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    on: bool,
    radio: String,
    speaker: String,
    monitor: bool,
    minutes: u32,
    with_contacts: bool,
    keep_days: u32,
}

/// A recording kept from the last minutes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    /// When it begins.
    pub at_ms: i64,
    pub seconds: f32,
    pub freq_hz: Option<u64>,
    pub mode: String,
    pub call: String,
    /// The contact it belongs to.
    pub contact: Option<i64>,
    /// Stays whatever its age.
    pub keep: bool,
    /// What the operator's program made of it. It can be wrong.
    pub text: String,
}

/// What a kept piece is about.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct About {
    pub freq_hz: Option<u64>,
    pub mode: String,
    pub call: String,
    pub contact: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Playing {
    pub what: String,
    pub at: f32,
    pub of: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub name: String,
    pub seconds: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceView {
    #[serde(flatten)]
    pub settings: Settings,
    /// Sound comes in now.
    listening: bool,
    level: Level,
    /// Seconds remembered.
    past: f32,
    playing: Option<Playing>,
    /// Seconds of microphone so far, while it is open.
    recording: Option<f32>,
    mic_level: Level,
    /// The last take waits to be heard or saved, in seconds.
    take: Option<f32>,
    /// How many recordings there are. Changes when one comes or goes.
    clips: usize,
    folder: String,
    /// The folder to give the program that sends the messages.
    messages: String,
    problem: String,
}

/// What to play.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Play {
    Last { seconds: u32 },
    Clip { id: String },
    Take { operator: String },
    Message { operator: String, name: String },
}

/// An open device. Dropping it closes it.
pub trait Open {
    fn fault(&self) -> Option<String>;
}

/// The sound cards. Tests have their own.
pub trait Sound {
    fn input(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String>;
    fn output(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String>;
}

pub struct Cards;

impl Open for fathom_audio::AudioStream {
    fn fault(&self) -> Option<String> {
        fathom_audio::AudioStream::fault(self)
    }
}

impl Sound for Cards {
    fn input(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
        let stream =
            fathom_audio::device::open_input(Some(name), ring).map_err(|e| e.to_string())?;
        Ok((stream.format().sample_rate_hz, Box::new(stream)))
    }

    fn output(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
        let stream =
            fathom_audio::device::open_output(Some(name), ring).map_err(|e| e.to_string())?;
        Ok((stream.format().sample_rate_hz, Box::new(stream)))
    }
}

#[derive(Debug, Serialize)]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

pub fn devices() -> Result<Devices, String> {
    let names = |all: Result<Vec<fathom_audio::AudioDevice>, fathom_audio::AudioError>| {
        let mut names: Vec<String> = all
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|d| d.name)
            .collect();
        names.dedup();
        Ok::<_, String>(names)
    };
    Ok(Devices {
        inputs: names(fathom_audio::device::input_devices())?,
        outputs: names(fathom_audio::device::output_devices())?,
    })
}

struct Playback {
    what: String,
    samples: Vec<i16>,
    at: usize,
}

#[derive(Default)]
struct State {
    settings: Settings,
    clips: Vec<Clip>,
    past: VecDeque<i16>,
    /// When the newest sample of `past` came.
    past_ms: i64,
    listening: bool,
    level: Level,
    playing: Option<Playback>,
    /// The microphone that is wanted open.
    mic: Option<String>,
    mic_level: Level,
    take: Vec<f32>,
    problem: String,
    /// Playback devices the station has for its radio.
    station: Vec<String>,
    /// Until then a voice may key the radio, so this computer is silent.
    hushed: Option<Instant>,
}

impl State {
    fn most(&self) -> usize {
        self.settings.minutes as usize * 60 * RATE as usize
    }

    fn hushed(&self) -> Result<(), String> {
        if self.hushed.is_some_and(|until| Instant::now() < until) {
            return Err("voice keying is armed, and your microphone could send this".into());
        }
        Ok(())
    }

    /// The speaker, when what is played there cannot reach the radio.
    fn speaker(&self) -> Result<String, String> {
        self.hushed()?;
        let speaker = &self.settings.speaker;
        if speaker.is_empty() {
            return Err("choose your speaker first".into());
        }
        if *speaker == self.settings.radio || self.station.contains(speaker) {
            return Err(format!(
                "{speaker} is the radio's sound card. Choose your own speaker"
            ));
        }
        Ok(speaker.clone())
    }
}

pub struct Voice {
    file: PathBuf,
    folder: PathBuf,
    state: Mutex<State>,
}

fn problem_of(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// A name that can only be a file in the folder it is meant for.
fn plain(name: &str) -> Result<&str, String> {
    let fits = !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if fits {
        Ok(name)
    } else {
        Err("use letters, digits and hyphens for that name".into())
    }
}

/// `K1ABC/P` as a folder: `K1ABC-P`.
pub fn folder_of(operator: &str) -> Result<String, String> {
    let name = operator.trim().to_ascii_uppercase().replace('/', "-");
    plain(&name).map(str::to_string)
}

impl Voice {
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("voice.json");
        let folder = logbook.with_extension("voice");
        let read = |path: &Path| std::fs::read(path).ok();
        let settings: Settings = read(&file)
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let clips: Vec<Clip> = read(&folder.join("clips.json"))
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let voice = Self {
            file,
            folder,
            state: Mutex::new(State {
                settings: Settings {
                    minutes: settings.minutes.clamp(1, 10),
                    ..settings
                },
                // A name in the list becomes a path.
                clips: clips.into_iter().filter(|c| plain(&c.id).is_ok()).collect(),
                ..State::default()
            }),
        };
        let _ = voice.expire(crate::desk::now_ms());
        voice
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn view(&self) -> VoiceView {
        let state = self.state();
        let seconds = |n: usize| n as f32 / RATE as f32;
        VoiceView {
            settings: state.settings.clone(),
            listening: state.listening,
            level: state.level,
            past: seconds(state.past.len()),
            playing: state.playing.as_ref().map(|p| Playing {
                what: p.what.clone(),
                at: seconds(p.at),
                of: seconds(p.samples.len()),
            }),
            recording: state.mic.as_ref().map(|_| seconds(state.take.len())),
            mic_level: state.mic_level,
            take: (state.mic.is_none() && !state.take.is_empty())
                .then(|| seconds(state.take.len())),
            clips: state.clips.len(),
            folder: self.folder.display().to_string(),
            messages: self.folder.join("messages").display().to_string(),
            problem: state.problem.clone(),
        }
    }

    /// The recordings, newest first.
    pub fn clips(&self) -> Vec<Clip> {
        self.state().clips.iter().rev().cloned().collect()
    }

    /// The playback devices the station has open for its radio.
    pub fn set_station(&self, devices: Vec<String>) {
        let mut state = self.state();
        state.station = devices;
        if state.speaker().is_err() {
            state.playing = None;
        }
    }

    /// Play nothing for `time`, since a voice may key the radio. Called again
    /// for as long as that is so.
    pub fn hush(&self, time: Duration) {
        let mut state = self.state();
        state.hushed = Some(Instant::now() + time);
        state.playing = None;
        state.mic = None;
    }

    /// How voice keying listens to this operator.
    pub fn vox(&self, operator: &str) -> Result<VoxArm, String> {
        let operator = folder_of(operator)?;
        let state = self.state();
        let profile = state.settings.profiles.get(&operator).cloned();
        let profile = profile.unwrap_or_default().sane();
        Ok(VoxArm {
            on: true,
            threshold_db: profile.vox_db,
            hang_ms: profile.hang_ms,
            gain_db: profile.gain_db,
            ..VoxArm::default()
        })
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut state = self.state();
        let mut next = state.settings.clone();
        change(&mut next);
        let text = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, text).map_err(problem_of("cannot keep the voice settings"))?;
        if !next.on || next.radio != state.settings.radio {
            state.past.clear();
            state.level = Level::default();
        }
        if !next.on {
            // Off is off: nothing recorded or played goes on.
            state.playing = None;
            state.mic = None;
            state.take.clear();
        }
        state.problem.clear();
        state.settings = next;
        let most = state.most();
        let over = state.past.len().saturating_sub(most);
        state.past.drain(..over);
        Ok(())
    }

    pub fn set(&self, edit: Edit) -> Result<VoiceView, String> {
        for name in [&edit.radio, &edit.speaker] {
            if name.len() > 200 || name.chars().any(char::is_control) {
                return Err("that is not a sound card".into());
            }
        }
        let same = !edit.speaker.is_empty() && edit.speaker == edit.radio;
        if same || self.state().station.contains(&edit.speaker) {
            return Err("that speaker is the radio's sound card. Choose your own".into());
        }
        self.change(|s| {
            s.on = edit.on;
            s.radio = edit.radio;
            s.speaker = edit.speaker;
            s.monitor = edit.monitor;
            s.minutes = edit.minutes.clamp(1, 10);
            s.with_contacts = edit.with_contacts;
            s.keep_days = edit.keep_days.min(3_650);
        })?;
        self.expire(crate::desk::now_ms())?;
        Ok(self.view())
    }

    pub fn set_profile(&self, operator: &str, profile: Profile) -> Result<VoiceView, String> {
        let operator = folder_of(operator)?;
        self.change(|s| {
            s.profiles.insert(operator, profile.sane());
        })?;
        Ok(self.view())
    }

    /// The program that writes recordings down, or its model.
    pub fn choose(&self, path: Option<PathBuf>, model: bool) -> Result<VoiceView, String> {
        self.change(|s| match (model, path) {
            (true, path) => s.model = path,
            (false, None) => (s.reader, s.model) = (None, None),
            (false, path) => s.reader = path,
        })?;
        Ok(self.view())
    }

    fn save_clips(&self, clips: &[Clip]) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(clips).map_err(|e| e.to_string())?;
        let (path, part) = (
            self.folder.join("clips.json"),
            self.folder.join("clips.part"),
        );
        std::fs::write(&part, text)
            .and_then(|()| std::fs::rename(&part, &path))
            .map_err(problem_of("cannot keep the list of recordings"))
    }

    /// Change the list of recordings, on the disk first.
    fn with_clips(&self, change: impl FnOnce(&mut Vec<Clip>)) -> Result<(), String> {
        let mut state = self.state();
        let mut next = state.clips.clone();
        change(&mut next);
        if next != state.clips {
            self.save_clips(&next)?;
            state.clips = next;
        }
        Ok(())
    }

    fn clip_path(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.folder.join(format!("{}.wav", plain(id)?)))
    }

    /// Delete the recordings that are past their time.
    fn expire(&self, now_ms: i64) -> Result<(), String> {
        let gone: Vec<String> = {
            let state = self.state();
            let days = i64::from(state.settings.keep_days);
            let old = now_ms - days * 86_400_000;
            let gone = |c: &&Clip| days > 0 && !c.keep && c.at_ms < old;
            state
                .clips
                .iter()
                .filter(gone)
                .map(|c| c.id.clone())
                .collect()
        };
        gone.iter().try_for_each(|id| self.drop_clip(id))
    }

    pub fn drop_clip(&self, id: &str) -> Result<(), String> {
        match std::fs::remove_file(self.clip_path(id)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("cannot delete the recording: {e}"));
            }
            _ => {}
        }
        self.with_clips(|clips| clips.retain(|c| c.id != id))
    }

    /// Have a recording stay whatever its age, or not.
    pub fn hold_clip(&self, id: &str, keep: bool) -> Result<(), String> {
        self.with_clips(|clips| {
            for clip in clips.iter_mut().filter(|c| c.id == id) {
                clip.keep = keep;
            }
        })
    }

    /// Save the last `seconds` of what the radio gave.
    pub fn keep(&self, seconds: u32, about: About) -> Result<Clip, String> {
        let (samples, end_ms) = {
            let state = self.state();
            if state.clips.len() >= MOST_CLIPS {
                return Err("there are too many recordings. Delete some first".into());
            }
            (last(&state.past, seconds), state.past_ms)
        };
        if samples.is_empty() {
            return Err("nothing has been heard yet".into());
        }
        let long = samples.len() as f32 / RATE as f32;
        let at_ms = end_ms - (long * 1_000.0) as i64;
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let short = |text: &str| {
            let text = text.trim().chars().filter(|c| !c.is_control());
            text.take(40).collect::<String>()
        };
        let clip = Clip {
            id: format!("{at_ms}-{:08x}", u32::from_le_bytes(bytes)),
            at_ms,
            seconds: long,
            freq_hz: about.freq_hz,
            mode: short(&about.mode),
            call: short(&about.call).to_ascii_uppercase(),
            contact: about.contact,
            ..Clip::default()
        };
        std::fs::create_dir_all(&self.folder).map_err(problem_of("cannot keep recordings"))?;
        sound::write_wav(&self.clip_path(&clip.id)?, &samples)?;
        self.with_clips(|clips| clips.push(clip.clone()))?;
        self.expire(end_ms)?;
        Ok(clip)
    }

    /// Where an operator's messages are.
    fn messages_of(&self, operator: &str) -> Result<PathBuf, String> {
        Ok(self.folder.join("messages").join(folder_of(operator)?))
    }

    pub fn messages(&self, operator: &str) -> Result<Vec<Message>, String> {
        let Ok(files) = std::fs::read_dir(self.messages_of(operator)?) else {
            return Ok(Vec::new());
        };
        let mut out: Vec<Message> = files
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                let name = path.file_stem()?.to_str()?;
                let wav = path.extension().is_some_and(|e| e == "wav");
                (wav && plain(name).is_ok()).then_some(())?;
                let bytes = file.metadata().ok()?.len().saturating_sub(44);
                Some(Message {
                    name: name.into(),
                    seconds: bytes as f32 / 2.0 / RATE as f32,
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Open the operator's microphone for a check or a message.
    pub fn record(&self, operator: &str) -> Result<(), String> {
        let operator = folder_of(operator)?;
        let mut state = self.state();
        if !state.settings.on {
            return Err("switch the voice panel on first".into());
        }
        state.hushed()?;
        let mic = state
            .settings
            .profiles
            .get(&operator)
            .map(|p| p.mic.clone());
        let mic = mic
            .filter(|m| !m.is_empty())
            .ok_or("choose the microphone first")?;
        if mic == state.settings.radio {
            return Err(format!("{mic} is the radio, not a microphone"));
        }
        state.playing = None;
        state.take.clear();
        state.mic_level = Level::default();
        state.problem.clear();
        state.mic = Some(mic);
        Ok(())
    }

    pub fn stop(&self) {
        let mut state = self.state();
        state.playing = None;
        state.mic = None;
    }

    /// The take as it would be saved.
    fn shaped(&self, operator: &str) -> Result<Vec<i16>, String> {
        let operator = folder_of(operator)?;
        let (take, profile) = {
            let state = self.state();
            let profile = state.settings.profiles.get(&operator).cloned();
            (state.take.clone(), profile.unwrap_or_default().sane())
        };
        let kept = sound::trimmed(&take);
        if kept.len() < RATE as usize / 5 {
            return Err("nothing was heard on the microphone".into());
        }
        Ok(profile.shape(kept).into_iter().map(sound::to_i16).collect())
    }

    /// Save the take as the operator's message `name`, over an older one.
    pub fn save_message(&self, operator: &str, name: &str) -> Result<Vec<Message>, String> {
        let name = plain(name)?;
        if self.state().mic.is_some() {
            return Err("stop the recording first".into());
        }
        let samples = self.shaped(operator)?;
        let folder = self.messages_of(operator)?;
        std::fs::create_dir_all(&folder).map_err(problem_of("cannot keep messages"))?;
        sound::write_wav(&folder.join(format!("{name}.wav")), &samples)?;
        self.state().take.clear();
        self.messages(operator)
    }

    pub fn drop_message(&self, operator: &str, name: &str) -> Result<Vec<Message>, String> {
        let path = self
            .messages_of(operator)?
            .join(format!("{}.wav", plain(name)?));
        std::fs::remove_file(path).map_err(problem_of("cannot delete the message"))?;
        self.messages(operator)
    }

    /// Play something on the operator's speaker.
    pub fn play(&self, play: &Play) -> Result<(), String> {
        {
            let state = self.state();
            state.speaker()?;
            if !state.settings.on {
                return Err("switch the voice panel on first".into());
            }
            if state.mic.is_some() {
                return Err("stop the recording first".into());
            }
        }
        let (what, samples) = match play {
            Play::Last { seconds } => (
                format!("Last {seconds} s"),
                last(&self.state().past, *seconds),
            ),
            Play::Clip { id } => (id.clone(), sound::read_wav(&self.clip_path(id)?)?),
            Play::Take { operator } => ("Your recording".into(), self.shaped(operator)?),
            Play::Message { operator, name } => {
                let file = format!("{}.wav", plain(name)?);
                let path = self.messages_of(operator)?.join(file);
                (name.clone(), sound::read_wav(&path)?)
            }
        };
        if samples.is_empty() {
            return Err("nothing has been heard yet".into());
        }
        self.state().playing = Some(Playback {
            what,
            samples,
            at: 0,
        });
        Ok(())
    }

    /// Have the operator's program write a recording down. It can take
    /// minutes.
    pub fn read_out(&self, id: &str) -> Result<String, String> {
        let (program, model) = {
            let settings = &self.state().settings;
            let program = settings.reader.clone();
            let program = program.ok_or("choose a program for that first")?;
            (program, settings.model.clone())
        };
        let text = written_by(&program, model.as_deref(), &self.clip_path(id)?)?;
        self.with_clips(|clips| {
            for clip in clips.iter_mut().filter(|c| c.id == id) {
                clip.text.clone_from(&text);
            }
        })?;
        Ok(text)
    }
}

/// Start the operator's program on `clip`, without a shell. With a model it
/// gets the arguments of whisper.cpp's command, and else only the file.
fn written_by(program: &Path, model: Option<&Path>, clip: &Path) -> Result<String, String> {
    let mut command = Command::new(program);
    match model {
        Some(model) => command.arg("-m").arg(model).arg("-f").arg(clip),
        None => command.arg(clip),
    };
    if model.is_some() {
        command.args(["-nt", "-np"]);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start the program: {e}"))?;
    let said = Arc::new(Mutex::new(Vec::new()));
    let reader = child.stdout.take().map(|stdout| {
        let said = said.clone();
        std::thread::spawn(move || {
            let mut stdout = stdout;
            let mut piece = [0; 1_024];
            while let Ok(n @ 1..) = stdout.read(&mut piece) {
                let mut said = said.lock().unwrap_or_else(|p| p.into_inner());
                if (said.len() as u64) < MAX_TEXT {
                    said.extend_from_slice(&piece[..n]);
                }
            }
        })
    });
    let began = Instant::now();
    let ended = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(ended) => break ended,
            None if began.elapsed() < LONGEST_READING => {
                std::thread::sleep(Duration::from_millis(50));
            }
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the program took too long and was stopped".into());
            }
        }
    };
    if !ended.success() {
        return Err(format!("the program ended with {ended}"));
    }
    // Something it left running could hold on to the pipe.
    let waited = Instant::now();
    while reader.as_ref().is_some_and(|r| !r.is_finished())
        && waited.elapsed() < Duration::from_secs(1)
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    let said = said.lock().unwrap_or_else(|p| p.into_inner());
    let text = String::from_utf8_lossy(&said);
    let words: Vec<&str> = text.split_whitespace().collect();
    let text: String = words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    if text.is_empty() {
        return Err("the program wrote nothing".into());
    }
    Ok(text)
}

fn last(past: &VecDeque<i16>, seconds: u32) -> Vec<i16> {
    let from = past.len().saturating_sub(seconds as usize * RATE as usize);
    past.range(from..).copied().collect()
}

struct Input {
    name: String,
    ring: Arc<SpscRing<f32>>,
    convert: Convert,
    open: Box<dyn Open>,
}

struct Output {
    name: String,
    ring: Arc<SpscRing<f32>>,
    rate: u32,
    convert: Convert,
    open: Box<dyn Open>,
}

/// The thread that has the sound cards open.
pub struct Engine<S> {
    voice: Arc<Voice>,
    sound: S,
    radio: Option<Input>,
    mic: Option<Input>,
    speaker: Option<Output>,
    /// Device names that failed, and when they may be tried again.
    failed: BTreeMap<&'static str, Instant>,
    raw: Vec<f32>,
    ours: Vec<f32>,
}

impl<S: Sound> Engine<S> {
    pub fn new(voice: Arc<Voice>, sound: S) -> Self {
        Self {
            voice,
            sound,
            radio: None,
            mic: None,
            speaker: None,
            failed: BTreeMap::new(),
            raw: vec![0.0; 8_192],
            ours: Vec::new(),
        }
    }

    /// Runs until `before`, called each time, says to stop.
    pub fn run(mut self, mut before: impl FnMut() -> bool) {
        while before() {
            let busy = self.step(crate::desk::now_ms());
            std::thread::sleep(Duration::from_millis(if busy { 25 } else { 200 }));
        }
    }

    fn input(&mut self, what: &'static str, name: &str) -> Option<Input> {
        if self.failed.get(what).is_some_and(|at| at.elapsed() < AGAIN) {
            return None;
        }
        let ring = Arc::new(SpscRing::new(RING));
        let opened = self
            .sound
            .input(name, ring.clone())
            .and_then(|(rate, open)| Ok((Convert::new(rate, RATE)?, open)));
        match opened {
            Ok((convert, open)) => {
                self.failed.remove(what);
                self.voice.state().problem.clear();
                Some(Input {
                    name: name.into(),
                    ring,
                    convert,
                    open,
                })
            }
            Err(why) => {
                self.fail(what, &why);
                None
            }
        }
    }

    fn fail(&mut self, what: &'static str, why: &str) {
        self.failed.insert(what, Instant::now());
        self.voice.state().problem = format!("{what}: {why}");
    }

    /// Bring the devices in line with what is wanted, and move the sound.
    /// Says whether anything is open.
    pub fn step(&mut self, now_ms: i64) -> bool {
        let voice = self.voice.clone();
        let (radio, mic, speaker) = {
            let state = voice.state();
            let on = state.settings.on;
            let radio = &state.settings.radio;
            let sounds = state.playing.is_some() || state.settings.monitor;
            (
                (on && !radio.is_empty()).then(|| radio.clone()),
                state.mic.clone().filter(|_| on),
                state.speaker().ok().filter(|_| on && sounds),
            )
        };
        if self.radio.as_ref().map(|i| &i.name) != radio.as_ref() {
            self.radio = None;
            self.radio = radio.and_then(|name| self.input(RADIO, &name));
        }
        if self.mic.as_ref().map(|i| &i.name) != mic.as_ref() {
            self.mic = None;
            let wanted = mic.is_some();
            self.mic = mic.and_then(|name| self.input(MIC, &name));
            if wanted && self.mic.is_none() {
                // Asked for once. The operator asks again.
                voice.state().mic = None;
                self.failed.remove(MIC);
            }
        }
        if self.speaker.as_ref().map(|o| &o.name) != speaker.as_ref() {
            self.speaker = None;
            if let Some(name) = speaker {
                self.speaker = self.open_speaker(&name);
            }
        }
        self.hear(now_ms);
        self.record();
        self.speak();
        voice.state().listening = self.radio.is_some();
        self.radio.is_some() || self.mic.is_some() || self.speaker.is_some()
    }

    fn open_speaker(&mut self, name: &str) -> Option<Output> {
        if self
            .failed
            .get(SPEAKER)
            .is_some_and(|at| at.elapsed() < AGAIN)
        {
            return None;
        }
        let ring = Arc::new(SpscRing::new(RING));
        let opened = self
            .sound
            .output(name, ring.clone())
            .and_then(|(rate, open)| Ok((rate, Convert::new(RATE, rate)?, open)));
        match opened {
            Ok((rate, convert, open)) => {
                self.failed.remove(SPEAKER);
                Some(Output {
                    name: name.into(),
                    ring,
                    rate,
                    convert,
                    open,
                })
            }
            Err(why) => {
                self.voice.state().playing = None;
                self.fail(SPEAKER, &why);
                None
            }
        }
    }

    /// Everything new on `input`, at our rate, into `self.ours`.
    fn drain(input: &mut Input, raw: &mut [f32], ours: &mut Vec<f32>) -> Level {
        ours.clear();
        let mut heard = Vec::new();
        loop {
            let n = input.ring.pop_slice(raw);
            if n == 0 {
                break;
            }
            heard.extend_from_slice(&raw[..n]);
        }
        input.convert.add(&heard, ours);
        sound::level(&heard)
    }

    fn hear(&mut self, now_ms: i64) {
        let Some(input) = &mut self.radio else {
            return;
        };
        let level = Self::drain(input, &mut self.raw, &mut self.ours);
        if let Some(why) = input.open.fault() {
            self.radio = None;
            self.fail(RADIO, &why);
            return;
        }
        if self.ours.is_empty() {
            return;
        }
        let mut state = self.voice.state();
        state.level = smoothed(state.level, level);
        state
            .past
            .extend(self.ours.iter().map(|s| sound::to_i16(*s)));
        state.past_ms = now_ms;
        let over = state.past.len().saturating_sub(state.most());
        state.past.drain(..over);
        let monitor = state.settings.monitor && state.playing.is_none() && state.mic.is_none();
        drop(state);
        if let Some(out) = self.speaker.as_mut().filter(|_| monitor) {
            // Two clocks never agree. What is late is dropped, not queued up.
            if out.ring.len() < out.rate as usize / 3 {
                let mut played = Vec::new();
                out.convert.add(&self.ours, &mut played);
                let _ = out.ring.push_slice(&played);
            }
        }
    }

    fn record(&mut self) {
        let Some(input) = &mut self.mic else {
            return;
        };
        let level = Self::drain(input, &mut self.raw, &mut self.ours);
        if let Some(why) = input.open.fault() {
            self.mic = None;
            self.voice.state().mic = None;
            self.fail(MIC, &why);
            return;
        }
        if self.ours.is_empty() {
            return;
        }
        let mut state = self.voice.state();
        state.mic_level = Level {
            clipped: state.mic_level.clipped + level.clipped,
            ..smoothed(state.mic_level, level)
        };
        state.take.extend_from_slice(&self.ours);
        if state.take.len() >= LONGEST_TAKE_S * RATE as usize {
            state.take.truncate(LONGEST_TAKE_S * RATE as usize);
            state.mic = None;
        }
    }

    fn speak(&mut self) {
        let Some(out) = &mut self.speaker else {
            return;
        };
        if let Some(why) = out.open.fault() {
            self.speaker = None;
            self.voice.state().playing = None;
            self.fail(SPEAKER, &why);
            return;
        }
        // A fifth of a second ahead, so that Stop is heard at once.
        let ahead = out.rate as usize / 5;
        let mut state = self.voice.state();
        let Some(play) = &mut state.playing else {
            return;
        };
        while out.ring.len() < ahead && play.at < play.samples.len() {
            let to = (play.at + RATE as usize / 50).min(play.samples.len());
            let piece: Vec<f32> = play.samples[play.at..to]
                .iter()
                .map(|s| sound::from_i16(*s))
                .collect();
            let mut played = Vec::new();
            out.convert.add(&piece, &mut played);
            let _ = out.ring.push_slice(&played);
            play.at = to;
        }
        if play.at >= play.samples.len() && out.ring.is_empty() {
            state.playing = None;
        }
    }
}

const RADIO: &str = "The radio's sound card";
const MIC: &str = "The microphone";
const SPEAKER: &str = "The speaker";

/// A meter that rises at once and falls slowly, so a peak can be read.
fn smoothed(before: Level, now: Level) -> Level {
    Level {
        peak_db: now.peak_db.max(before.peak_db - 1.5),
        mean_db: before.mean_db + (now.mean_db - before.mean_db) * 0.3,
        clipped: now.clipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Rings = Arc<Mutex<BTreeMap<String, Arc<SpscRing<f32>>>>>;

    /// Sound cards that a test feeds and listens to.
    #[derive(Clone, Default)]
    struct Fake {
        rings: Rings,
        broken: Arc<Mutex<Option<String>>>,
    }

    struct FakeOpen(Rings, String, Arc<Mutex<Option<String>>>);
    impl Open for FakeOpen {
        fn fault(&self) -> Option<String> {
            self.2.lock().unwrap().clone()
        }
    }
    impl Drop for FakeOpen {
        fn drop(&mut self) {
            self.0.lock().unwrap().remove(&self.1);
        }
    }

    impl Fake {
        fn open(&self, name: &str, ring: Arc<SpscRing<f32>>) -> (u32, Box<dyn Open>) {
            self.rings.lock().unwrap().insert(name.into(), ring);
            let open = FakeOpen(self.rings.clone(), name.into(), self.broken.clone());
            (48_000, Box::new(open))
        }
        fn ring(&self, name: &str) -> Option<Arc<SpscRing<f32>>> {
            self.rings.lock().unwrap().get(name).cloned()
        }
    }

    impl Sound for Fake {
        fn input(
            &self,
            name: &str,
            ring: Arc<SpscRing<f32>>,
        ) -> Result<(u32, Box<dyn Open>), String> {
            if name == "gone" {
                return Err("no such device".into());
            }
            Ok(self.open(name, ring))
        }
        fn output(
            &self,
            name: &str,
            ring: Arc<SpscRing<f32>>,
        ) -> Result<(u32, Box<dyn Open>), String> {
            Ok(self.open(name, ring))
        }
    }

    fn tone(seconds: f32, amp: f32) -> Vec<f32> {
        (0..(seconds * 48_000.0) as usize)
            .map(|i| amp * (std::f32::consts::TAU * 700.0 * i as f32 / 48_000.0).sin())
            .collect()
    }

    fn edit() -> Edit {
        Edit {
            on: true,
            radio: "rig in".into(),
            speaker: "desk".into(),
            monitor: false,
            minutes: 1,
            with_contacts: false,
            keep_days: 30,
        }
    }

    struct Bench {
        dir: PathBuf,
        voice: Arc<Voice>,
        fake: Fake,
        engine: Engine<Fake>,
    }

    fn bench(name: &str) -> Bench {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let voice = Arc::new(Voice::open(&dir.join("log.sqlite")));
        let fake = Fake::default();
        let engine = Engine::new(voice.clone(), fake.clone());
        Bench {
            dir,
            voice,
            fake,
            engine,
        }
    }

    impl Bench {
        fn feed(&mut self, name: &str, sound: &[f32]) {
            for piece in sound.chunks(4_800) {
                let _ = self.fake.ring(name).unwrap().push_slice(piece);
                self.engine.step(1_000_000);
            }
        }
    }

    #[test]
    fn nothing_is_open_until_it_is_switched_on_and_nothing_after() {
        let mut b = bench("off");
        assert!(!b.engine.step(0) && b.fake.rings.lock().unwrap().is_empty());
        assert!(b.voice.play(&Play::Last { seconds: 5 }).is_err());
        b.voice.set(edit()).unwrap();
        assert!(b.engine.step(0) && b.fake.ring("rig in").is_some());
        assert!(b.fake.ring("desk").is_none(), "only while it plays");
        b.feed("rig in", &tone(2.0, 0.25));
        let view = b.voice.view();
        assert!(view.listening && (view.past - 2.0).abs() < 0.05);
        assert!((view.level.peak_db + 12.0).abs() < 1.0);
        b.voice
            .set(Edit {
                on: false,
                ..edit()
            })
            .unwrap();
        assert!(!b.engine.step(0) && b.fake.rings.lock().unwrap().is_empty());
        assert_eq!(b.voice.view().past, 0.0);
        std::fs::remove_dir_all(b.dir).unwrap();
    }

    #[test]
    fn the_past_is_heard_again_only_on_a_speaker_that_is_not_the_radio() {
        let mut b = bench("replay");
        let same = Edit {
            speaker: "rig in".into(),
            ..edit()
        };
        assert!(b.voice.set(same).is_err());
        b.voice.set(edit()).unwrap();
        b.engine.step(0);
        b.feed("rig in", &tone(1.0, 0.25));
        // The station has this one for its radio.
        b.voice.set_station(vec!["desk".into()]);
        assert!(b.voice.play(&Play::Last { seconds: 9 }).is_err());
        b.voice.set_station(Vec::new());
        b.voice.play(&Play::Last { seconds: 9 }).unwrap();
        b.engine.step(0);
        let ring = b.fake.ring("desk").unwrap();
        let mut out = vec![0.0; 9_600];
        let mut heard = 0;
        let mut peak = 0.0_f32;
        for _ in 0..40 {
            let n = ring.pop_slice(&mut out);
            heard += n;
            peak = out[..n].iter().fold(peak, |m, s| m.max(s.abs()));
            b.engine.step(0);
        }
        assert!((heard as i32 - 48_000).abs() < 1_500, "{heard}");
        assert!((peak - 0.25).abs() < 0.03, "{peak}");
        assert!(b.voice.view().playing.is_none());
        b.engine.step(0);
        assert!(b.fake.ring("desk").is_none(), "closed when it has ended");
        // The station takes the speaker while something plays.
        b.voice.play(&Play::Last { seconds: 9 }).unwrap();
        b.voice.set_station(vec!["desk".into()]);
        b.engine.step(0);
        assert!(b.voice.view().playing.is_none() && b.fake.ring("desk").is_none());
        std::fs::remove_dir_all(b.dir).unwrap();
    }

    #[test]
    fn nothing_is_played_while_a_voice_may_key_the_radio() {
        let mut b = bench("hush");
        let monitor = Edit {
            monitor: true,
            ..edit()
        };
        b.voice.set(monitor).unwrap();
        b.engine.step(0);
        b.feed("rig in", &tone(1.0, 0.25));
        b.voice.play(&Play::Last { seconds: 9 }).unwrap();
        b.engine.step(0);
        assert!(b.fake.ring("desk").is_some());
        b.voice.hush(Duration::from_millis(80));
        b.engine.step(0);
        assert!(b.fake.ring("desk").is_none(), "closed at once");
        let why = b.voice.play(&Play::Last { seconds: 9 }).unwrap_err();
        assert!(why.contains("voice keying is armed"), "{why}");
        std::thread::sleep(Duration::from_millis(100));
        b.voice.play(&Play::Last { seconds: 9 }).unwrap();

        let profile = Profile {
            vox_db: f32::NAN,
            hang_ms: 9_000,
            gain_db: 6.0,
            ..Profile::default()
        };
        b.voice.set_profile("K1ABC/P", profile).unwrap();
        let arm = b.voice.vox("k1abc/p").unwrap();
        assert_eq!(
            (arm.threshold_db, arm.hang_ms, arm.gain_db),
            (-30.0, 3_000, 6.0)
        );
        assert!(arm.on && !arm.renew && arm.problem().is_none());
        std::fs::remove_dir_all(b.dir).unwrap();
    }

    #[test]
    fn a_piece_is_kept_with_its_contact_until_its_time_is_over() {
        let mut b = bench("keep");
        b.voice.set(edit()).unwrap();
        assert!(b.voice.keep(10, About::default()).is_err());
        b.engine.step(0);
        for _ in 0..70 {
            b.feed("rig in", &tone(1.0, 0.2));
        }
        assert!((b.voice.view().past - 60.0).abs() < 0.01, "one minute");
        let about = || About {
            freq_hz: Some(14_250_000),
            mode: "SSB".into(),
            call: "k1abc".into(),
            contact: Some(7),
        };
        let clip = b.voice.keep(10, about()).unwrap();
        assert!((clip.seconds - 10.0).abs() < 0.01 && clip.at_ms == 990_000);
        assert_eq!((clip.call.as_str(), clip.contact), ("K1ABC", Some(7)));
        let stays = b.voice.keep(5, about()).unwrap();
        b.voice.hold_clip(&stays.id, true).unwrap();
        let again = Voice::open(&b.dir.join("log.sqlite"));
        // Both are from 1970, and only one was held.
        assert_eq!(again.clips().len(), 1);
        assert_eq!(again.clips()[0].id, stays.id);
        assert!(!b.voice.clip_path(&clip.id).unwrap().exists());
        assert!(b.voice.clip_path(&stays.id).unwrap().exists());
        assert!(b.voice.drop_clip("../log").is_err());
        again.drop_clip(&stays.id).unwrap();
        assert!(!again.clip_path(&stays.id).unwrap().exists());
        std::fs::remove_dir_all(b.dir).unwrap();
    }

    #[test]
    fn a_message_is_recorded_shaped_and_kept_for_its_operator() {
        let mut b = bench("message");
        assert!(b.voice.record("N0CALL").is_err(), "off");
        b.voice.set(edit()).unwrap();
        assert!(b.voice.record("N0CALL").is_err(), "no microphone chosen");
        let mic = |name: &str| Profile {
            mic: name.into(),
            gain_db: 6.0,
            ..Profile::default()
        };
        b.voice.set_profile("N0CALL", mic("rig in")).unwrap();
        assert!(b.voice.record("N0CALL").is_err(), "that is the radio");
        b.voice.set_profile("N0CALL", mic("gone")).unwrap();
        b.voice.record("N0CALL").unwrap();
        b.engine.step(0);
        let view = b.voice.view();
        assert!(view.recording.is_none() && view.problem.contains("no such device"));
        b.voice.set_profile("n0call", mic("headset")).unwrap();
        b.voice.record("N0CALL").unwrap();
        b.engine.step(0);
        b.feed("headset", &vec![0.0; 48_000]);
        b.feed("headset", &tone(1.0, 0.2));
        assert!(b.voice.save_message("N0CALL", "cq").is_err(), "still open");
        b.voice.stop();
        b.engine.step(0);
        assert!(b.fake.ring("headset").is_none());
        assert!(b.voice.save_message("N0CALL", "../cq").is_err());
        let kept = b.voice.save_message("N0CALL", "cq").unwrap();
        assert!(kept[0].name == "cq" && (kept[0].seconds - 1.1).abs() < 0.05);
        let path = b.dir.join("log.voice/messages/N0CALL/cq.wav");
        let samples = sound::read_wav(&path).unwrap();
        let loudest = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((loudest as f32 / 32_768.0 - 0.42).abs() < 0.04, "{loudest}");
        assert!(b.voice.messages("K1ABC").unwrap().is_empty());
        assert!(b.voice.save_message("N0CALL", "cq").is_err(), "used up");
        b.voice.drop_message("N0CALL", "cq").unwrap();
        assert!(b.voice.messages("N0CALL").unwrap().is_empty());
        std::fs::remove_dir_all(b.dir).unwrap();
    }

    #[test]
    fn a_card_that_fails_is_named_and_not_hammered() {
        let mut b = bench("fault");
        b.voice.set(edit()).unwrap();
        b.engine.step(0);
        *b.fake.broken.lock().unwrap() = Some("unplugged".into());
        b.engine.step(0);
        let view = b.voice.view();
        assert!(!view.listening && view.problem.contains("unplugged"));
        *b.fake.broken.lock().unwrap() = None;
        b.engine.step(0);
        assert!(b.fake.ring("rig in").is_none(), "too soon");
        b.engine.failed.clear();
        b.engine.step(0);
        assert!(b.voice.view().listening && b.voice.view().problem.is_empty());
        std::fs::remove_dir_all(b.dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_recording_is_written_down_by_the_chosen_program_without_a_shell() {
        use std::os::unix::fs::PermissionsExt;
        let mut b = bench("text");
        b.voice.set(edit()).unwrap();
        b.engine.step(0);
        b.feed("rig in", &tone(1.0, 0.2));
        let id = b.voice.keep(1, About::default()).unwrap().id;
        assert!(b.voice.read_out(&id).is_err(), "nothing chosen");
        let program = b.dir.join("reader; touch mark");
        std::fs::write(&program, "#!/bin/sh\necho \"$@\"\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        b.voice.choose(Some(program), false).unwrap();
        let text = b.voice.read_out(&id).unwrap();
        assert!(text.ends_with(&format!("{id}.wav")) && !text.starts_with("-m"));
        b.voice.choose(Some("model.bin".into()), true).unwrap();
        let text = b.voice.read_out(&id).unwrap();
        assert!(text.starts_with("-m model.bin -f ") && text.ends_with("-nt -np"));
        assert_eq!(b.voice.clips()[0].text, text);
        std::fs::remove_dir_all(b.dir).unwrap();
    }
}
