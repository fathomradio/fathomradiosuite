// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Sends an operator's voice for the station owner.
//!
//! It plays a recorded message when an app asks for one with a
//! [`MessageRequest`](fathom_ipc::MessageRequest) of the voice kind, and it
//! can send the microphone while an app keeps it armed: keyed by voice (VOX),
//! or while the operator holds a key or a pedal. Either way it takes
//! the station's transmit lease, so the station's key guard, watchdog,
//! passive receive and the other senders' leases all apply.
//!
//! What it sends is a file in the operator's folder of messages, or the
//! microphone named on the command line while it is armed. It has no way to
//! send received or replayed sound. A second card can play the recorded
//! message to the operator while it is sent.
//!
//! It stops and unkeys at once on a stop request, when the lease ends, the
//! station goes away, a sound card fails, or the radio leaves its band or its
//! phone mode. Nothing resumes by itself.

pub mod gate;
pub mod message;

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fathom_audio::SpscRing;
use fathom_ipc::{MessagePhase, MessageState, VoiceSound, VoiceState, VoxArm, VoxState};
use fathom_rig::PttSwitch;

use gate::{Gate, Limits};
use message::Convert;

/// Silence between keying and the first sound, for the radio's relays.
const LEAD: Duration = Duration::from_millis(80);
/// The same for the live voice of a device. The pieces that come meanwhile
/// are a reserve, so that a slow moment on the network is not heard.
const LIVE_LEAD: Duration = Duration::from_millis(300);
/// How long the key is held after the last sound has left.
const TAIL: Duration = Duration::from_millis(60);
/// Sound handed to the card ahead of time. Little, so a stop is a stop.
const AHEAD_MS: usize = 60;
/// Silence between two parts of a message, such as the digits of a number.
const BETWEEN_MS: usize = 40;
/// Microphone sound kept from before the voice was noticed.
const BEFORE_MS: usize = 200;
/// An armed VOX that is not renewed ends after this.
pub const ARMED_FOR: Duration = Duration::from_secs(15);
/// How long a held key counts without being told again. An app that hangs
/// must not leave the radio keyed.
pub const HELD_FOR: Duration = Duration::from_secs(1);
/// One over may not last longer. The microphone may be open by mistake.
pub const LONGEST_OVER: Duration = Duration::from_secs(90);
/// The live voice of a device ends when no piece of it came for this long.
/// The key must not stay down because a network went away.
pub const SILENT_FOR: Duration = Duration::from_millis(700);
/// Live sound that waits to go out. More than this means that it comes faster
/// than it was spoken, or that the card stands still.
const MOST_WAITING_MS: usize = 1_500;
/// Room between the sound card and this program.
const RING: usize = 1 << 17;
/// Requests remembered, so that a retry does not send twice.
const REMEMBERED: usize = 32;

/// An open sound card. Dropping it closes it.
pub trait Open {
    /// Why it stopped working, if it did.
    fn fault(&self) -> Option<String>;
}

/// The sound cards. Tests have their own.
pub trait Sound {
    /// Open a microphone. Gives its rate.
    ///
    /// # Errors
    ///
    /// The card cannot be opened.
    fn input(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String>;
    /// Open the card that feeds the radio. Gives its rate.
    ///
    /// # Errors
    ///
    /// The card cannot be opened.
    fn output(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String>;
}

/// This computer's sound cards.
pub struct Cards;

impl Open for fathom_audio::AudioStream {
    fn fault(&self) -> Option<String> {
        fathom_audio::AudioStream::fault(self)
    }
}

impl Sound for Cards {
    fn input(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
        let stream = fathom_audio::open_input(Some(name), ring).map_err(|e| e.to_string())?;
        Ok((stream.format().sample_rate_hz, Box::new(stream)))
    }

    fn output(&self, name: &str, ring: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
        let stream = fathom_audio::open_output(Some(name), ring).map_err(|e| e.to_string())?;
        Ok((stream.format().sample_rate_hz, Box::new(stream)))
    }
}

/// Where the transmit lease comes from.
pub trait Source {
    /// Take the lease. Nothing is keyed yet.
    ///
    /// # Errors
    ///
    /// The station refused it, or is not there.
    fn take(&mut self) -> io::Result<PttSwitch>;
}

/// What the owner set up on the command line.
#[derive(Clone, Debug)]
pub struct Setup {
    /// The folder of recorded messages.
    pub messages: PathBuf,
    /// The sound card that feeds the radio.
    pub output: String,
    /// The operator's microphone, for VOX.
    pub mic: Option<String>,
    /// The longest message, in seconds.
    pub most_s: u32,
    /// Send the live voice that an app hands over, such as the station gateway
    /// from a paired device.
    pub live: bool,
    /// Where the operator hears a message while it is sent.
    pub monitor: Option<String>,
}

/// What the station said.
#[derive(Clone, Debug)]
pub enum Heard {
    /// An app asks for a message.
    Play {
        /// Who asks.
        client: String,
        /// The request.
        id: String,
        /// The message's name, or several joined by `+`.
        name: String,
    },
    /// An app wants a request, or all of its requests, stopped.
    Stop {
        /// Who asks.
        client: String,
        /// The request, or empty for all.
        id: String,
    },
    /// A piece of a live voice.
    Sound(VoiceSound),
    /// An app arms or disarms VOX, or keeps it armed.
    Vox(VoxArm),
    /// The radio's dial and mode. `live` is false once they are old.
    Rig {
        /// The dial in hertz.
        hz: u64,
        /// The mode.
        mode: String,
        /// The radio answers.
        live: bool,
    },
    /// The station went away.
    Lost,
}

struct Card {
    ring: Arc<SpscRing<f32>>,
    rate: u32,
    open: Box<dyn Open>,
}

struct Mic {
    ring: Arc<SpscRing<f32>>,
    convert: Convert,
    open: Box<dyn Open>,
    gate: Gate,
    /// The last moments, for the start of a word.
    before: VecDeque<f32>,
    speaking: bool,
}

/// A card that plays the message to the operator.
struct Monitor {
    ring: Arc<SpscRing<f32>>,
    convert: Convert,
    open: Box<dyn Open>,
}

struct Armed {
    client: String,
    /// The operator holds a key to talk.
    by_hand: bool,
    /// When the app last said that it is held.
    held: Option<Instant>,
    band: u8,
    gain: f32,
    limits: Limits,
    renewed: Instant,
}

/// A transmission that goes on.
struct Over {
    switch: PttSwitch,
    /// The asking app and its request. `None` for the voice.
    request: Option<(String, String)>,
    name: String,
    queue: VecDeque<f32>,
    keyed: Instant,
    /// Unkey at this time.
    ends: Option<Instant>,
    /// Its sound is a live voice from another device.
    live: Option<Live>,
}

/// The live voice of a device.
struct Live {
    convert: Convert,
    /// The number of the next piece.
    next: u32,
    /// When the last one came.
    heard: Instant,
    /// The operator let go.
    last: bool,
}

/// The sender. [`Voice::hear`] takes in what the station said and
/// [`Voice::step`], called every few milliseconds, does the rest.
pub struct Voice<S, L> {
    setup: Setup,
    sound: S,
    source: L,
    rig: Option<u8>,
    card: Option<Card>,
    monitor: Option<Monitor>,
    mic: Option<Mic>,
    armed: Option<Armed>,
    over: Option<Over>,
    done: VecDeque<String>,
    problem: String,
    /// What became of requests, not told yet.
    news: Vec<MessageState>,
}

impl<S: Sound, L: Source> Voice<S, L> {
    /// A sender that is silent until asked.
    pub fn new(setup: Setup, sound: S, source: L) -> Self {
        Self {
            setup,
            sound,
            source,
            rig: None,
            card: None,
            monitor: None,
            mic: None,
            armed: None,
            over: None,
            done: VecDeque::new(),
            problem: String::new(),
            news: Vec::new(),
        }
    }

    /// What became of the messages apps asked for, since the last call.
    pub fn news(&mut self) -> Vec<MessageState> {
        std::mem::take(&mut self.news)
    }

    fn tell(&mut self, id: &str, phase: MessagePhase, note: &str) {
        self.news.push(MessageState {
            request_id: id.into(),
            phase,
            note: note.into(),
            text: String::new(),
            client: String::new(),
        });
    }

    /// What to tell the other apps.
    #[must_use]
    pub fn state(&self) -> VoiceState {
        let over = self.over.as_ref();
        VoiceState {
            sending: over.map(|o| o.name.clone()).unwrap_or_default(),
            request_id: over
                .and_then(|o| o.request.as_ref())
                .map(|(_, id)| id.clone())
                .unwrap_or_default(),
            vox: match (&self.armed, over) {
                (None, _) => VoxState::Off,
                (Some(_), Some(o)) if o.request.is_none() => VoxState::Open,
                _ => VoxState::Armed,
            },
            by_hand: self.armed.as_ref().is_some_and(|a| a.by_hand),
            takes_hand: true,
            takes_sound: self.setup.live,
            takes_parts: true,
            microphone: self.setup.mic.is_some(),
            output: self.setup.output.clone(),
            problem: self.problem.clone(),
            client: String::new(),
        }
    }

    /// Take in what the station said.
    pub fn hear(&mut self, heard: Heard, now: Instant) {
        match heard {
            Heard::Play { client, id, name } => {
                if !self.is_new(&id) {
                    return;
                }
                self.problem.clear();
                match self.play(client, id.clone(), &name, now) {
                    Ok(()) => self.tell(&id, MessagePhase::Sending, ""),
                    Err(why) => {
                        self.tell(&id, MessagePhase::Refused, &why);
                        self.problem = why;
                    }
                }
            }
            Heard::Sound(piece) => self.live(&piece, now),
            Heard::Stop { client, id } => {
                let voice = self.armed.as_ref().is_some_and(|a| a.client == client);
                if id.is_empty() && voice {
                    self.disarm("");
                }
                let asked = |(who, which): &(String, String)| {
                    *who == client && (id.is_empty() || *which == id)
                };
                if self
                    .over
                    .as_ref()
                    .and_then(|o| o.request.as_ref())
                    .is_some_and(asked)
                {
                    self.told_end(MessagePhase::Stopped, "stopped by the app");
                    self.end("");
                }
            }
            Heard::Vox(arm) => self.arm(&arm, now),
            Heard::Rig { hz, mode, live } => {
                let band = (live && phone(&mode)).then(|| band_of(hz)).flatten();
                if band != self.rig {
                    self.rig = band;
                    if self.over.is_some() {
                        self.end("the radio changed band or mode");
                    }
                    if self.armed.is_some() {
                        self.disarm("the radio changed band or mode, so VOX is off");
                    }
                }
            }
            Heard::Lost => {
                self.rig = None;
                if self.over.is_some() || self.armed.is_some() {
                    self.end("the station went away");
                    self.disarm("the station went away, so VOX is off");
                }
            }
        }
    }

    /// Remember a request. False for one that was seen before.
    fn is_new(&mut self, id: &str) -> bool {
        if self.done.iter().any(|done| done == id) {
            return false;
        }
        self.done.push_back(id.into());
        if self.done.len() > REMEMBERED {
            self.done.pop_front();
        }
        true
    }

    /// Take in a piece of a live voice. The first one keys. A piece of
    /// something that ended, or that never began, is dropped.
    fn live(&mut self, piece: &VoiceSound, now: Instant) {
        let id = &piece.request_id;
        let Some(samples) = piece.samples() else {
            return;
        };
        let samples: Vec<f32> = samples.iter().map(|s| f32::from(*s) / 32_768.0).collect();
        let from = |o: &&mut Over| {
            let who = o.request.as_ref();
            who.is_some_and(|(client, which)| *client == piece.client && which == id)
        };
        if let Some(over) = self.over.as_mut().filter(from) {
            let Some(live) = &mut over.live else {
                return;
            };
            if live.last {
                return;
            }
            if piece.n != live.next {
                self.end("a part of the voice is missing");
                return;
            }
            live.next += 1;
            live.heard = now;
            live.last = piece.last;
            let mut sound = Vec::new();
            live.convert.add(&samples, &mut sound);
            over.queue.extend(sound);
            let rate = self.card.as_ref().map_or(48_000, |c| c.rate) as usize;
            if over.queue.len() > rate * MOST_WAITING_MS / 1_000 {
                self.end("the voice came faster than it can be sent");
            }
            return;
        }
        // Only the press itself begins one, never what follows it.
        if piece.n != 0 || !self.setup.live || !self.is_new(id) {
            return;
        }
        self.problem.clear();
        match self.go_live(piece, &samples, now) {
            Ok(()) => self.tell(id, MessagePhase::Sending, ""),
            Err(why) => {
                self.tell(id, MessagePhase::Refused, &why);
                self.problem = why;
            }
        }
    }

    fn go_live(&mut self, piece: &VoiceSound, samples: &[f32], now: Instant) -> Result<(), String> {
        if self.over.is_some() {
            return Err("something is being sent already".into());
        }
        if self.rig.is_none() {
            return Err(NO_PHONE.into());
        }
        let rate = self.open_card()?;
        let mut convert = Convert::new(VoiceSound::RATE, rate)?;
        let mut queue = Vec::new();
        convert.add(samples, &mut queue);
        let name = if piece.label.is_empty() {
            "a live voice"
        } else {
            &piece.label
        };
        let request = (piece.client.clone(), piece.request_id.clone());
        self.begin(Some(request), name, queue.into(), now)?;
        if let Some(over) = &mut self.over {
            over.live = Some(Live {
                convert,
                next: 1,
                heard: now,
                last: piece.last,
            });
        }
        Ok(())
    }

    fn arm(&mut self, arm: &VoxArm, now: Instant) {
        if !arm.on {
            // Anyone may switch it off.
            self.disarm("");
            return;
        }
        let limits = Limits {
            threshold_db: arm.threshold_db,
            hang_ms: arm.hang_ms,
        };
        let gain = 10_f32.powf(arm.gain_db.clamp(-20.0, 20.0) / 20.0);
        if let Some(armed) = &mut self.armed {
            if armed.client == arm.client
                && armed.by_hand == arm.by_hand
                && armed.limits == limits
                && armed.gain == gain
            {
                armed.renewed = now;
                armed.held = (arm.by_hand && arm.talk).then_some(now);
                return;
            }
            if armed.client != arm.client {
                self.problem = "another app uses VOX".into();
                return;
            }
        }
        if arm.renew {
            // It was disarmed meanwhile. Only the operator arms it again.
            return;
        }
        self.disarm("");
        self.problem.clear();
        let armed = self.rig.ok_or(NO_PHONE).and_then(|band| {
            let mic = self.setup.mic.clone().ok_or("no microphone was named")?;
            Ok((band, mic))
        });
        let opened = armed.map_err(str::to_string).and_then(|(band, mic)| {
            self.open_card()?;
            Ok((band, self.open_mic(&mic, limits)?))
        });
        match opened {
            Ok((band, mic)) => {
                self.mic = Some(mic);
                self.armed = Some(Armed {
                    client: arm.client.clone(),
                    by_hand: arm.by_hand,
                    // Arming is one act, talking the next.
                    held: None,
                    band,
                    gain,
                    limits,
                    renewed: now,
                });
            }
            Err(why) => {
                self.card = None;
                self.problem = why;
            }
        }
    }

    fn disarm(&mut self, why: &str) {
        if self.over.as_ref().is_some_and(|o| o.request.is_none()) {
            self.end(why);
        }
        self.armed = None;
        self.mic = None;
        if self.over.is_none() {
            self.card = None;
        }
        if !why.is_empty() {
            self.problem = why.into();
        }
    }

    fn open_card(&mut self) -> Result<u32, String> {
        if let Some(card) = &self.card {
            return Ok(card.rate);
        }
        let ring = Arc::new(SpscRing::new(RING));
        let (rate, open) = self.sound.output(&self.setup.output, ring.clone())?;
        self.card = Some(Card { ring, rate, open });
        Ok(rate)
    }

    fn open_mic(&self, name: &str, limits: Limits) -> Result<Mic, String> {
        let to = self.card.as_ref().map_or(48_000, |c| c.rate);
        let ring = Arc::new(SpscRing::new(RING));
        let (rate, open) = self.sound.input(name, ring.clone())?;
        Ok(Mic {
            ring,
            convert: Convert::new(rate, to)?,
            open,
            gate: Gate::new(limits, to),
            before: VecDeque::new(),
            speaking: false,
        })
    }

    fn play(&mut self, client: String, id: String, name: &str, now: Instant) -> Result<(), String> {
        if self.over.is_some() {
            return Err("something is being sent already".into());
        }
        if self.rig.is_none() {
            return Err(NO_PHONE.into());
        }
        // All of it is read before anything is keyed, so a part that is
        // missing never leaves a hole in a message on the air.
        let parts = message::parts(&self.setup.messages, name, self.setup.most_s)?;
        let rate = self.open_card()?;
        let mut queue = Vec::new();
        for (samples, from) in &parts {
            if !queue.is_empty() {
                queue.extend(std::iter::repeat_n(0.0, rate as usize * BETWEEN_MS / 1_000));
            }
            Convert::new(*from, rate)?.add(samples, &mut queue);
        }
        self.begin(Some((client, id)), name, queue.into(), now)?;
        // The message goes out whether or not the operator can hear it.
        match self.open_monitor(rate) {
            Ok(monitor) => self.monitor = monitor,
            Err(why) => self.problem = format!("you cannot hear the message: {why}"),
        }
        Ok(())
    }

    fn open_monitor(&self, from: u32) -> Result<Option<Monitor>, String> {
        let Some(name) = &self.setup.monitor else {
            return Ok(None);
        };
        let ring = Arc::new(SpscRing::new(RING));
        let (rate, open) = self.sound.output(name, ring.clone())?;
        Ok(Some(Monitor {
            ring,
            convert: Convert::new(from, rate)?,
            open,
        }))
    }

    /// Take the lease and key.
    fn begin(
        &mut self,
        request: Option<(String, String)>,
        name: &str,
        queue: VecDeque<f32>,
        now: Instant,
    ) -> Result<(), String> {
        let keyed = self.source.take().and_then(|switch| {
            // The guard would unkey as this returns. `switch` does that when
            // the over is dropped, and has the watchdog.
            std::mem::forget(switch.key()?);
            Ok(switch)
        });
        match keyed {
            Ok(switch) => {
                self.over = Some(Over {
                    switch,
                    request,
                    name: name.into(),
                    queue,
                    keyed: now,
                    ends: None,
                    live: None,
                });
                Ok(())
            }
            Err(why) => {
                if self.armed.is_none() {
                    self.card = None;
                }
                Err(why.to_string())
            }
        }
    }

    /// Say how the message on the air ended. The first word counts.
    fn told_end(&mut self, phase: MessagePhase, note: &str) {
        let id = self
            .over
            .as_mut()
            .and_then(|o| o.request.as_mut())
            .map(|(_, id)| std::mem::take(id));
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            self.tell(&id, phase, note);
        }
    }

    /// Unkey now, and drop every sound that has not left.
    fn end(&mut self, why: &str) {
        self.told_end(MessagePhase::Stopped, why);
        if let Some(over) = self.over.take() {
            let unkeyed = over.switch.release();
            // What the card still has must not go out later.
            self.card = None;
            self.monitor = None;
            drop(over);
            if let Err(e) = unkeyed {
                self.problem = format!("the radio may still be keyed: {e}");
                return;
            }
        }
        if !why.is_empty() {
            self.problem = why.into();
        }
    }

    /// Move the sound on. Says whether anything is going on.
    pub fn step(&mut self, now: Instant) -> bool {
        let fault = [
            self.card.as_ref().and_then(|c| c.open.fault()),
            self.mic.as_ref().and_then(|m| m.open.fault()),
        ];
        if let Some(why) = fault.into_iter().flatten().next() {
            self.told_end(MessagePhase::Stopped, "the sound card failed");
            self.end("");
            self.disarm("");
            self.card = None;
            self.problem = format!("the sound card failed: {why}");
        }
        if let Some(why) = self.monitor.as_ref().and_then(|m| m.open.fault()) {
            self.monitor = None;
            self.problem = format!("you cannot hear the message: {why}");
        }
        if self
            .armed
            .as_ref()
            .is_some_and(|a| now.saturating_duration_since(a.renewed) >= ARMED_FOR)
        {
            self.disarm("the app that started VOX does not answer, so VOX is off");
        }
        self.listen(now);
        self.send(now);
        self.over.is_some() || self.armed.is_some()
    }

    fn listen(&mut self, now: Instant) {
        let (Some(mic), Some(armed)) = (&mut self.mic, &self.armed) else {
            return;
        };
        let (mut raw, mut heard) = ([0.0; 2_048], Vec::new());
        loop {
            let n = mic.ring.pop_slice(&mut raw);
            if n == 0 {
                break;
            }
            mic.convert.add(&raw[..n], &mut heard);
        }
        for s in &mut heard {
            *s = (*s * armed.gain).clamp(-1.0, 1.0);
        }
        mic.speaking = if armed.by_hand {
            armed
                .held
                .is_some_and(|at| now.saturating_duration_since(at) < HELD_FOR)
        } else {
            mic.gate.hear(&heard)
        };
        mic.before.extend(heard);
        match &mut self.over {
            // While a message goes out, the microphone does not.
            Some(over) if over.request.is_some() => {
                mic.before.clear();
                return;
            }
            Some(over) if mic.speaking => {
                over.queue.append(&mut mic.before);
                return;
            }
            _ => {}
        }
        // What comes after the last word stays here, so the over can end.
        let rate = self.card.as_ref().map_or(48_000, |c| c.rate) as usize;
        // Nobody meant what came before the key was held.
        let keep = if armed.by_hand { 0 } else { BEFORE_MS };
        let old = mic.before.len().saturating_sub(rate * keep / 1_000);
        mic.before.drain(..old);
        if !mic.speaking {
            return;
        }
        let queue = std::mem::take(&mut mic.before);
        let ready = if self.rig == Some(armed.band) {
            self.open_card()
        } else {
            Err(NO_PHONE.into())
        };
        self.problem.clear();
        if let Err(why) = ready.and_then(|_| self.begin(None, "", queue, now)) {
            // Trying again for every word would hammer the station.
            self.disarm(&format!("VOX is off: {why}"));
        }
    }

    fn send(&mut self, now: Instant) {
        let Some(over) = &mut self.over else {
            return;
        };
        if !over.switch.is_keyed() {
            let voice = over.request.is_none();
            self.end("the station ended the transmission");
            if voice {
                self.disarm("the station ended the transmission, so VOX is off");
            }
            return;
        }
        if over.request.is_none() && now.saturating_duration_since(over.keyed) >= LONGEST_OVER {
            self.disarm("one over took too long, so VOX is off");
            return;
        }
        if let Some(live) = &over.live {
            let why = if now.saturating_duration_since(over.keyed) >= LONGEST_OVER {
                "one over took too long"
            } else if !live.last && now.saturating_duration_since(live.heard) >= SILENT_FOR {
                "the voice stopped coming"
            } else {
                ""
            };
            if !why.is_empty() {
                self.end(why);
                return;
            }
        }
        let lead = match &over.live {
            Some(live) if !live.last => LIVE_LEAD,
            _ => LEAD,
        };
        if now.saturating_duration_since(over.keyed) < lead {
            return;
        }
        let Some(card) = &self.card else {
            self.end("the sound card is closed");
            return;
        };
        let ahead = card.rate as usize * AHEAD_MS / 1_000;
        let room = ahead.saturating_sub(card.ring.len()).min(over.queue.len());
        if room > 0 {
            let piece: Vec<f32> = over.queue.drain(..room).collect();
            let _ = card.ring.push_slice(&piece);
            if let Some(monitor) = &mut self.monitor {
                let mut copy = Vec::new();
                monitor.convert.add(&piece, &mut copy);
                let _ = monitor.ring.push_slice(&copy);
            }
            over.ends = None;
        }
        let speaking = match &over.live {
            Some(live) => !live.last,
            None => over.request.is_none() && self.mic.as_ref().is_some_and(|m| m.speaking),
        };
        if over.queue.is_empty() && !speaking {
            let left = Duration::from_secs_f64(card.ring.len() as f64 / f64::from(card.rate));
            let ends = *over.ends.get_or_insert(now + left + TAIL);
            if now >= ends {
                let armed = self.armed.is_some();
                let card = self.card.take();
                self.told_end(MessagePhase::Sent, "");
                self.end("");
                // Everything has left, so an armed VOX keeps the card open.
                self.card = card.filter(|_| armed);
            }
        }
    }
}

const NO_PHONE: &str = "the radio is not known to be on a band in a phone mode";

/// Whether `mode` sends what the sound card gives it as voice. The data
/// variants are how many radios take sound from the computer.
fn phone(mode: &str) -> bool {
    matches!(
        mode.trim().to_ascii_uppercase().as_str(),
        "USB"
            | "LSB"
            | "SSB"
            | "AM"
            | "FM"
            | "FMN"
            | "PKTUSB"
            | "PKTLSB"
            | "PKTFM"
            | "PKTAM"
            | "USB-D"
            | "LSB-D"
            | "FM-D"
            | "AM-D"
    )
}

/// A number for each amateur band, in the widest limits of any region.
fn band_of(hz: u64) -> Option<u8> {
    const KHZ: [(u64, u64); 19] = [
        (135, 138),
        (472, 479),
        (1_800, 2_000),
        (3_500, 4_000),
        (5_250, 5_450),
        (7_000, 7_300),
        (10_100, 10_150),
        (14_000, 14_350),
        (18_068, 18_168),
        (21_000, 21_450),
        (24_890, 24_990),
        (28_000, 29_700),
        (50_000, 54_000),
        (70_000, 71_000),
        (144_000, 148_000),
        (222_000, 225_000),
        (420_000, 450_000),
        (902_000, 928_000),
        (1_240_000, 1_300_000),
    ];
    let at = KHZ
        .iter()
        .position(|(low, high)| (low * 1_000..=high * 1_000).contains(&hz))?;
    u8::try_from(at).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_rig::ptt::FakePtt;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    type Rings = Arc<Mutex<BTreeMap<String, Arc<SpscRing<f32>>>>>;

    #[derive(Clone, Default)]
    struct Fake {
        rings: Rings,
        broken: Arc<Mutex<Option<String>>>,
    }

    struct FakeOpen(Fake, String);
    impl Open for FakeOpen {
        fn fault(&self) -> Option<String> {
            self.0.broken.lock().unwrap().clone()
        }
    }
    impl Drop for FakeOpen {
        fn drop(&mut self) {
            self.0.rings.lock().unwrap().remove(&self.1);
        }
    }

    impl Fake {
        fn open(&self, name: &str, ring: Arc<SpscRing<f32>>) -> (u32, Box<dyn Open>) {
            self.rings.lock().unwrap().insert(name.into(), ring);
            (48_000, Box::new(FakeOpen(self.clone(), name.into())))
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

    struct Lease(FakePtt, Arc<Mutex<Option<String>>>);
    impl Source for Lease {
        fn take(&mut self) -> io::Result<PttSwitch> {
            if let Some(why) = self.1.lock().unwrap().clone() {
                return Err(io::Error::other(why));
            }
            PttSwitch::new(Box::new(self.0.clone()), Duration::from_secs(120))
        }
    }

    /// A sender with a pretend radio, sound cards and clock.
    struct Bench {
        voice: Voice<Fake, Lease>,
        cards: Fake,
        ptt: FakePtt,
        busy: Arc<Mutex<Option<String>>>,
        now: Instant,
        folder: PathBuf,
        /// What the radio got, and what part of it while keyed.
        sent: Vec<f32>,
        unkeyed: usize,
    }

    fn bench(name: &str) -> Bench {
        let folder =
            std::env::temp_dir().join(format!("fathom-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("N0CALL")).unwrap();
        // One second at half scale.
        let wav = message::tests::wav(&[16_384; 16_000], 16_000, 1);
        std::fs::write(folder.join("N0CALL/cq.wav"), wav).unwrap();
        let (cards, ptt, busy) = (Fake::default(), FakePtt::new(), Arc::default());
        let setup = Setup {
            messages: folder.clone(),
            output: "rig".into(),
            mic: Some("mic".into()),
            most_s: 60,
            live: true,
            monitor: None,
        };
        let mut voice = Voice::new(setup, cards.clone(), Lease(ptt.clone(), Arc::clone(&busy)));
        let now = Instant::now();
        voice.hear(rig(14_250_000, "USB"), now);
        Bench {
            voice,
            cards,
            ptt,
            busy,
            now,
            folder,
            sent: Vec::new(),
            unkeyed: 0,
        }
    }

    fn rig(hz: u64, mode: &str) -> Heard {
        Heard::Rig {
            hz,
            mode: mode.into(),
            live: true,
        }
    }

    fn cq(id: &str) -> Heard {
        Heard::Play {
            client: "logger".into(),
            id: id.into(),
            name: "N0CALL/cq".into(),
        }
    }

    fn arm(on: bool, renew: bool) -> Heard {
        Heard::Vox(VoxArm {
            on,
            renew,
            client: "logger".into(),
            ..VoxArm::default()
        })
    }

    fn piece(id: &str, n: u32, level: i16, last: bool) -> Heard {
        let piece = VoiceSound {
            request_id: id.into(),
            n,
            last,
            client: "gateway".into(),
            ..VoiceSound::default()
        };
        // A tenth of a second.
        Heard::Sound(piece.with_samples(&[level; 800]))
    }

    #[test]
    fn a_number_is_put_together_from_its_digits() {
        let mut b = bench("parts");
        // Half a second at another rate.
        let wav = message::tests::wav(&[16_384; 4_000], 8_000, 1);
        std::fs::write(b.folder.join("N0CALL/n7.wav"), wav).unwrap();
        let ask = |id: &str, name: &str| Heard::Play {
            client: "logger".into(),
            id: id.into(),
            name: name.into(),
        };
        b.hear(ask("m1", "N0CALL/cq+N0CALL/n7+N0CALL/n7"));
        b.run(2_500, 0.0);
        assert!(!b.ptt.is_keyed());
        let loud = b.sent.iter().filter(|s| **s > 0.4).count();
        assert!((94_000..97_000).contains(&loud), "{loud}");
        assert_eq!(b.ptt.log().iter().filter(|(on, _)| *on).count(), 1);
        // A digit that was never recorded: nothing goes out.
        b.hear(ask("m2", "N0CALL/cq+N0CALL/n8"));
        assert!(!b.ptt.is_keyed());
        assert!(b.problem().contains("no message n8"), "{}", b.problem());
        assert_eq!(b.ptt.log().iter().filter(|(on, _)| *on).count(), 1);
    }

    #[test]
    fn a_live_voice_goes_out_while_its_pieces_come() {
        let mut b = bench("live");
        for n in 0..10 {
            b.hear(piece("v1", n, 16_384, n == 9));
            b.run(100, 0.0);
            assert!(b.ptt.is_keyed(), "piece {n}");
        }
        assert_eq!(b.voice.state().sending, "a live voice");
        b.run(400, 0.0);
        assert!(!b.ptt.is_keyed());
        assert_eq!(b.phases("v1"), [MessagePhase::Sending, MessagePhase::Sent]);
        let loud = b.sent.iter().filter(|s| **s > 0.4).count();
        assert!((47_000..49_000).contains(&loud), "{loud}");
        assert_eq!(b.unkeyed, 0);
        // What ended is not taken up again, whatever comes late.
        for n in [0, 10] {
            b.hear(piece("v1", n, 16_384, false));
            b.run(100, 0.0);
            assert!(!b.ptt.is_keyed());
        }
        assert_eq!(b.ptt.log().iter().filter(|(on, _)| *on).count(), 1);
    }

    #[test]
    fn a_live_voice_ends_with_its_connection() {
        let mut b = bench("gone");
        b.hear(piece("v1", 0, 9_000, false));
        b.run(600, 0.0);
        assert!(b.ptt.is_keyed(), "a slow moment");
        b.run(200, 0.0);
        assert!(!b.ptt.is_keyed());
        assert!(b.problem().contains("stopped coming"));
        b.hear(piece("v1", 1, 9_000, false));
        b.run(100, 0.0);
        assert!(!b.ptt.is_keyed(), "it does not resume");
        assert_eq!(
            b.phases("v1"),
            [MessagePhase::Sending, MessagePhase::Stopped]
        );

        // A piece that is missing, and more than was spoken.
        b.hear(piece("v2", 0, 9_000, false));
        b.hear(piece("v2", 2, 9_000, false));
        assert!(!b.ptt.is_keyed());
        assert!(b.problem().contains("missing"));
        for n in 0..20 {
            b.hear(piece("v3", n, 9_000, false));
        }
        assert!(!b.ptt.is_keyed());
        assert!(b.problem().contains("faster"));

        // The app's stop, another band, and the longest over.
        b.hear(piece("v4", 0, 9_000, false));
        b.hear(Heard::Stop {
            client: "gateway".into(),
            id: "v4".into(),
        });
        assert!(!b.ptt.is_keyed());
        b.hear(piece("v5", 0, 9_000, false));
        b.hear(rig(14_100_000, "CW"));
        assert!(!b.ptt.is_keyed());
        b.hear(piece("v6", 0, 9_000, false));
        assert_eq!(b.phases("v6"), [MessagePhase::Refused]);
        b.hear(rig(14_250_000, "USB"));
        let most = u32::try_from(LONGEST_OVER.as_millis() / 100).unwrap();
        for n in 0..=most {
            b.hear(piece("v7", n, 9_000, false));
            b.run(100, 0.0);
        }
        assert!(!b.ptt.is_keyed());
        assert!(b.problem().contains("too long"));
    }

    #[test]
    fn a_live_voice_needs_the_owners_leave_and_its_turn() {
        let mut b = bench("leave");
        b.hear(cq("m1"));
        b.hear(piece("v1", 0, 9_000, false));
        assert_eq!(b.phases("v1"), [MessagePhase::Refused]);
        b.hear(piece("v1", 1, 9_000, false));
        b.run(1_500, 0.0);
        assert_eq!(b.voice.state().sending, "");
        b.voice.setup.live = false;
        assert!(!b.voice.state().takes_sound);
        b.hear(piece("v2", 0, 9_000, false));
        assert!(!b.ptt.is_keyed());
    }

    impl Bench {
        fn hear(&mut self, heard: Heard) {
            self.voice.hear(heard, self.now);
        }
        /// Let `ms` go by with `mic` at the microphone.
        fn run(&mut self, ms: u64, mic: f32) {
            for _ in 0..ms / 5 {
                self.now += Duration::from_millis(5);
                if let Some(ring) = self.cards.ring("mic") {
                    let _ = ring.push_slice(&[mic; 240]);
                }
                self.voice.step(self.now);
                if let Some(ring) = self.cards.ring("rig") {
                    let mut out = [0.0; 240];
                    let n = ring.pop_slice(&mut out);
                    self.sent.extend_from_slice(&out[..n]);
                    if !self.ptt.is_keyed() {
                        self.unkeyed += n;
                    }
                }
            }
        }
        fn problem(&self) -> String {
            self.voice.state().problem
        }

        /// What was told about request `id` since the last look.
        fn phases(&mut self, id: &str) -> Vec<MessagePhase> {
            let news = self.voice.news().into_iter();
            news.filter(|s| s.request_id == id)
                .map(|s| s.phase)
                .collect()
        }
    }

    #[test]
    fn a_message_goes_out_whole_between_key_and_unkey() {
        let mut b = bench("whole");
        assert!(b.cards.ring("rig").is_none() && b.cards.ring("mic").is_none());
        b.hear(cq("1"));
        assert!(b.ptt.is_keyed() && b.voice.state().sending == "N0CALL/cq");
        b.run(75, 0.0);
        assert!(b.sent.is_empty(), "the radio's relays come first");
        b.run(1_500, 0.0);
        assert!(!b.ptt.is_keyed() && b.unkeyed == 0);
        assert!((b.sent.len() as i32 - 48_000).abs() < 10);
        assert!((b.sent[24_000] - 0.5).abs() < 0.01);
        assert!(b.cards.ring("rig").is_none(), "closed afterwards");
        assert_eq!(b.phases("1"), [MessagePhase::Sending, MessagePhase::Sent]);
        // A retry of the same request is not a new one.
        b.hear(cq("1"));
        b.run(50, 0.0);
        let keyed = b.ptt.log().iter().filter(|(on, _)| *on).count();
        assert!(
            keyed == 1
                && b.voice.state()
                    == VoiceState {
                        microphone: true,
                        takes_sound: true,
                        takes_parts: true,
                        takes_hand: true,
                        output: "rig".into(),
                        ..VoiceState::default()
                    }
        );
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    #[test]
    fn a_stop_unkeys_at_once_and_nothing_is_left_to_send() {
        let mut b = bench("stop");
        b.hear(cq("1"));
        b.run(300, 0.0);
        let stop = |client: &str, id: &str| Heard::Stop {
            client: client.into(),
            id: id.into(),
        };
        b.hear(stop("someone", ""));
        b.hear(stop("logger", "2"));
        assert!(b.ptt.is_keyed(), "not theirs, and not that one");
        b.hear(cq("3"));
        assert!(b.problem().contains("already"));
        assert_eq!(b.phases("3"), [MessagePhase::Refused]);
        b.hear(stop("logger", ""));
        assert_eq!(b.phases("1"), [MessagePhase::Stopped]);
        assert!(!b.ptt.is_keyed() && b.cards.ring("rig").is_none());
        let sent = b.sent.len();
        b.run(500, 0.0);
        assert_eq!(b.sent.len(), sent);
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    #[test]
    fn nothing_is_sent_when_something_is_not_right() {
        let mut b = bench("refuse");
        let refused = |b: &mut Bench, id: &str, why: &str| {
            b.hear(cq(id));
            b.run(20, 0.0);
            assert!(b.problem().contains(why), "{}", b.problem());
            assert!(!b.ptt.log().iter().any(|(on, _)| *on), "{why}");
        };
        b.hear(rig(14_025_000, "CW"));
        refused(&mut b, "1", "phone mode");
        b.hear(rig(12_000_000, "USB"));
        refused(&mut b, "2", "phone mode");
        b.hear(Heard::Rig {
            hz: 14_250_000,
            mode: "USB".into(),
            live: false,
        });
        refused(&mut b, "3", "phone mode");
        b.hear(rig(14_250_000, "USB"));
        *b.busy.lock().unwrap() = Some("the station did not grant transmit: fathomcw-tx".into());
        refused(&mut b, "4", "fathomcw-tx");
        assert!(b.cards.ring("rig").is_none());
        *b.busy.lock().unwrap() = None;
        b.hear(Heard::Play {
            client: "x".into(),
            id: "5".into(),
            name: "../cq".into(),
        });
        assert!(b.problem().contains("not the name"));
        b.hear(Heard::Play {
            client: "x".into(),
            id: "6".into(),
            name: "tu".into(),
        });
        assert!(b.problem().contains("no message tu"));
        assert!(!b.ptt.log().iter().any(|(on, _)| *on));
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    #[test]
    fn a_band_change_a_lost_station_or_a_broken_card_ends_it() {
        for (n, name) in ["band", "lost", "card", "watchdog"].into_iter().enumerate() {
            let mut b = bench(name);
            b.hear(cq("1"));
            b.run(300, 0.0);
            assert!(b.ptt.is_keyed());
            match n {
                0 => b.hear(rig(21_250_000, "USB")),
                1 => b.hear(Heard::Lost),
                2 => *b.cards.broken.lock().unwrap() = Some("unplugged".into()),
                _ => b.voice.over.as_ref().unwrap().switch.release().unwrap(),
            }
            b.run(5, 0.0);
            assert!(!b.ptt.is_keyed() && !b.problem().is_empty(), "{name}");
            let phases = b.phases("1");
            assert_eq!(phases, [MessagePhase::Sending, MessagePhase::Stopped]);
            *b.cards.broken.lock().unwrap() = None;
            b.hear(rig(14_250_000, "USB"));
            b.run(500, 0.0);
            assert!(!b.ptt.is_keyed(), "{name}: nothing resumes");
            std::fs::remove_dir_all(b.folder).unwrap();
        }
    }

    #[test]
    fn a_voice_keys_only_while_vox_is_armed_and_from_its_first_sound() {
        let mut b = bench("vox");
        b.run(500, 0.4);
        assert!(!b.ptt.is_keyed() && b.cards.ring("mic").is_none());
        b.hear(arm(true, true));
        assert_eq!(b.voice.state().vox, VoxState::Off, "a renewal arms nothing");
        b.hear(arm(true, false));
        assert_eq!(b.voice.state().vox, VoxState::Armed);
        b.run(400, 0.001);
        assert!(!b.ptt.is_keyed());
        b.run(1_000, 0.4);
        assert!(b.ptt.is_keyed() && b.voice.state().vox == VoxState::Open);
        b.run(1_500, 0.0);
        assert!(!b.ptt.is_keyed() && b.voice.state().vox == VoxState::Armed);
        assert_eq!(b.unkeyed, 0);
        let loud = b.sent.iter().filter(|s| **s > 0.3).count();
        assert!(
            (loud as i32 - 48_000).abs() < 200,
            "every sample of it: {loud}"
        );
        // A message goes first, and the microphone stays out of it.
        b.sent.clear();
        b.hear(cq("1"));
        b.run(1_140, 0.9);
        assert!(b.sent.iter().all(|s| *s < 0.55));
        b.hear(Heard::Stop {
            client: "logger".into(),
            id: String::new(),
        });
        assert_eq!(b.voice.state().vox, VoxState::Off);
        b.run(500, 0.9);
        assert!(!b.ptt.is_keyed() && b.cards.ring("mic").is_none());
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    fn hand(renew: bool, talk: bool) -> Heard {
        Heard::Vox(VoxArm {
            on: true,
            by_hand: true,
            renew,
            talk,
            client: "logger".into(),
            ..VoxArm::default()
        })
    }

    #[test]
    fn a_held_key_sends_the_microphone_and_letting_go_unkeys() {
        let mut b = bench("hand");
        b.hear(hand(true, true));
        b.run(100, 0.4);
        assert_eq!(b.voice.state().vox, VoxState::Off, "it was not armed");
        // Arming says nothing on the air, even when a key is held already.
        b.hear(hand(false, true));
        b.run(500, 0.9);
        let state = b.voice.state();
        assert!(state.vox == VoxState::Armed && state.by_hand && !b.ptt.is_keyed());
        // However quiet, and only what is said while it is held.
        b.hear(hand(true, true));
        b.run(500, 0.01);
        assert!(b.ptt.is_keyed() && b.voice.state().vox == VoxState::Open);
        b.hear(hand(true, true));
        b.run(500, 0.01);
        b.hear(hand(true, false));
        b.run(300, 0.9);
        assert!(!b.ptt.is_keyed() && b.voice.state().vox == VoxState::Armed);
        assert_eq!(b.unkeyed, 0);
        assert!(
            b.sent.iter().all(|s| *s < 0.02),
            "nothing from before or after"
        );
        assert!((b.sent.len() as i32 - 48_000).abs() < 2_000);
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    #[test]
    fn a_held_key_that_is_not_told_again_lets_go_after_a_second() {
        let mut b = bench("dead-man");
        b.hear(hand(false, false));
        b.hear(hand(true, true));
        b.run(900, 0.4);
        assert!(b.ptt.is_keyed());
        b.run(300, 0.4);
        assert!(!b.ptt.is_keyed());
        // It is still armed. A change of band ends that while it is held too.
        b.hear(hand(true, true));
        b.run(100, 0.4);
        assert!(b.ptt.is_keyed());
        b.hear(rig(7_200_000, "LSB"));
        b.hear(hand(true, true));
        b.run(200, 0.4);
        assert!(!b.ptt.is_keyed() && b.voice.state().vox == VoxState::Off);
        // Keying by voice does not take over from holding, nor the reverse.
        b.hear(hand(false, false));
        b.hear(arm(true, true));
        b.run(500, 0.9);
        let state = b.voice.state();
        assert!(!b.ptt.is_keyed() && state.vox == VoxState::Armed && state.by_hand);
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    #[test]
    fn the_operator_hears_the_message_and_a_broken_monitor_stops_nothing() {
        let mut b = bench("monitor");
        b.voice.setup.monitor = Some("ears".into());
        let listen = |b: &mut Bench, ms: u64| {
            let mut heard = Vec::new();
            for _ in 0..ms / 5 {
                b.run(5, 0.0);
                if let Some(ring) = b.cards.ring("ears") {
                    let mut out = [0.0; 4_800];
                    let n = ring.pop_slice(&mut out);
                    heard.extend_from_slice(&out[..n]);
                }
            }
            heard
        };
        b.hear(cq("1"));
        let heard = listen(&mut b, 1_500);
        assert!((heard.len() as i32 - 48_000).abs() < 10);
        assert!((heard[24_000] - 0.5).abs() < 0.01);
        assert!(b.cards.ring("ears").is_none(), "closed afterwards");
        // The operator's live voice would come too late to be of use.
        b.hear(hand(false, false));
        b.hear(hand(true, true));
        assert!(listen(&mut b, 300).is_empty() && b.ptt.is_keyed());
        b.hear(arm(false, false));
        // It is unplugged in the middle.
        b.sent.clear();
        b.hear(cq("2"));
        b.run(300, 0.0);
        b.voice.monitor.as_mut().unwrap().open = Box::new(Unplugged);
        b.run(100, 0.0);
        assert!(b.ptt.is_keyed() && b.problem().contains("cannot hear"));
        b.run(1_200, 0.0);
        assert!((b.sent.len() as i32 - 48_000).abs() < 10 && !b.ptt.is_keyed());
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    struct Unplugged;
    impl Open for Unplugged {
        fn fault(&self) -> Option<String> {
            Some("unplugged".into())
        }
    }

    #[test]
    fn vox_goes_off_by_itself() {
        let armed = |name: &str| {
            let mut b = bench(name);
            b.hear(arm(true, false));
            b.run(50, 0.0);
            assert_eq!(b.voice.state().vox, VoxState::Armed);
            b
        };
        let off = |b: &mut Bench, why: &str| {
            b.run(20, 0.4);
            assert_eq!(b.voice.state().vox, VoxState::Off, "{why}");
            assert!(b.problem().contains(why), "{}", b.problem());
            b.run(300, 0.4);
            assert!(!b.ptt.is_keyed(), "{why}");
            let _ = std::fs::remove_dir_all(&b.folder);
        };
        // The app that armed it stopped saying so.
        let mut b = armed("quiet");
        b.run(14_000, 0.0);
        b.hear(arm(true, true));
        b.run(14_000, 0.0);
        assert_eq!(b.voice.state().vox, VoxState::Armed);
        b.run(1_500, 0.0);
        off(&mut b, "does not answer");
        let mut b = armed("moved");
        b.hear(rig(7_200_000, "LSB"));
        off(&mut b, "changed band");
        // Another sender has the lease. It is not asked again for each word.
        let mut b = armed("busy");
        *b.busy.lock().unwrap() = Some("held by fathomcw-tx".into());
        b.run(100, 0.4);
        off(&mut b, "held by fathomcw-tx");
        // An open microphone.
        let mut b = armed("stuck");
        for _ in 0..19 {
            b.run(5_000, 0.4);
            b.hear(arm(true, true));
        }
        off(&mut b, "took too long");
        let mut b = armed("other");
        b.hear(Heard::Vox(VoxArm {
            on: true,
            client: "x".into(),
            ..VoxArm::default()
        }));
        assert!(b.problem().contains("another app"));
        b.hear(Heard::Vox(VoxArm {
            client: "x".into(),
            ..VoxArm::default()
        }));
        assert_eq!(
            b.voice.state().vox,
            VoxState::Off,
            "anyone may switch it off"
        );
        std::fs::remove_dir_all(b.folder).unwrap();
    }

    #[test]
    fn modes_and_bands() {
        assert!(phone("usb") && phone("PKTUSB") && !phone("CW") && !phone("") && !phone("RTTY"));
        assert_eq!(band_of(28_000_000), band_of(29_600_000));
        assert_ne!(band_of(14_200_000), band_of(18_120_000));
        assert_eq!(band_of(27_000_000), None);
    }
}
