//! The keyer thread: one message at a time, from the queue to the air.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender as Channel, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_core::{SendEvent, SendSpeed, Sender};
use fathom_ipc::{MessagePhase, MessageState};
use fathom_rig::{KeyGuard, PttSwitch};
use parking_lot::Mutex;

use crate::tone::Tone;

/// Messages waiting behind the one being sent.
const QUEUE: usize = 8;
/// Longest text, in characters, as on the station bus.
const MAX_TEXT: usize = 200;
/// Request ids remembered, so a retry is not sent twice.
const REMEMBERED: usize = 256;
/// Tone is written in blocks this long, and stops are noticed between them.
const BLOCK_S: f64 = 0.005;
/// Tone kept ready for the sound card.
const AHEAD_S: f64 = 0.06;
/// A sound card that takes nothing for this long has stopped.
const STALL: Duration = Duration::from_secs(1);
/// How much longer than the message the transmitter may stay keyed.
const KEY_MARGIN: Duration = Duration::from_secs(2);
/// A key that moves later than this shifts what follows, so that no element
/// or gap is cut short.
const LATE: Duration = Duration::from_millis(2);
/// Fall of the last element.
const FALL: Duration = Duration::from_millis(5);

/// Where the tone goes.
pub trait ToneOut {
    /// Samples a second.
    fn rate(&self) -> u32;
    /// Samples written and not yet played.
    ///
    /// # Errors
    ///
    /// When the output has failed.
    fn queued(&mut self) -> io::Result<usize>;
    /// Queue samples without waiting.
    ///
    /// # Errors
    ///
    /// When they cannot be queued.
    fn write(&mut self, samples: &[f32]) -> io::Result<()>;
    /// The radio's key, for an output that closes it and plays no tone.
    fn key(&mut self) -> Option<&mut dyn KeyLine> {
        None
    }
}

/// A contact across the radio's key jack.
pub trait KeyLine {
    /// Close the key (`true`) or open it.
    ///
    /// # Errors
    ///
    /// When the contact could not be moved.
    fn set(&mut self, down: bool) -> io::Result<()>;
}

/// Permission to transmit, for one message.
pub struct Taken {
    /// Keys the transmitter. Dropping it unkeys and gives the lease back.
    pub switch: PttSwitch,
    /// Longest the owner allows.
    pub hold: Duration,
    /// Lease number, to match the owner's notice that it ended.
    pub lease: Option<u64>,
}

/// Who grants permission to transmit.
pub trait Source: Send {
    /// Ask for the transmitter, keyed for at most `max_key`.
    ///
    /// # Errors
    ///
    /// When it is refused or nobody answers.
    fn take(&mut self, max_key: Duration) -> io::Result<Taken>;
}

/// Text to send.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// The app that asked, or empty for the operator's own keyboard.
    pub client: String,
    /// Identity of the request. A repeat with the same id is not sent again.
    /// Empty for typed text.
    pub id: String,
    /// The key or button that asked, such as `F2`.
    pub label: String,
    pub text: String,
    /// Speed, or the keyer's own.
    pub wpm: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyerConfig {
    pub speed: SendSpeed,
    pub pitch_hz: f32,
    /// Peak of the tone, above 0 to 1.
    pub level: f32,
    /// From keying to the first element.
    pub lead: Duration,
    /// From the last sample handed to the sound card to unkeying. It covers
    /// the card's own delay.
    pub tail: Duration,
    /// Longest the transmitter may stay keyed.
    pub max_key: Duration,
}

impl Default for KeyerConfig {
    fn default() -> Self {
        Self {
            speed: SendSpeed::standard(20.0),
            pitch_hz: 600.0,
            level: 0.5,
            lead: Duration::from_millis(100),
            tail: Duration::from_millis(150),
            max_key: Duration::from_secs(60),
        }
    }
}

/// What the keyer did, for the operator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Armed,
    Disarmed,
    /// Arming failed, or the sound output failed later, for this reason.
    NotArmed(String),
    /// Shown only. The keyer is not armed.
    Unarmed(Message),
    Queued(Message),
    /// The message on the air has this text now.
    Changed(Message),
    /// The message on the air keeps its text, for this reason.
    Unchanged(Message, String),
    /// Not sent, for this reason.
    Refused(Message, String),
    /// The transmitter is keyed.
    Sending(Message),
    Sent(Message),
    /// Ended early or never started, for this reason.
    Stopped(Message, String),
}

impl Event {
    /// What to tell the app that asked for the message. None for the
    /// operator's own text.
    fn state(&self) -> Option<MessageState> {
        let (message, phase, note) = match self {
            Self::Unarmed(m) => (
                m,
                MessagePhase::Refused,
                "transmitting is not allowed in FathomCW",
            ),
            Self::Refused(m, why) => (m, MessagePhase::Refused, why.as_str()),
            Self::Sending(m) | Self::Changed(m) => (m, MessagePhase::Sending, ""),
            Self::Unchanged(m, why) => (m, MessagePhase::Sending, why.as_str()),
            Self::Sent(m) => (m, MessagePhase::Sent, ""),
            Self::Stopped(m, why) => (m, MessagePhase::Stopped, why.as_str()),
            _ => return None,
        };
        (!message.id.is_empty()).then(|| MessageState {
            request_id: message.id.clone(),
            phase,
            note: note.into(),
            text: message.text.clone(),
            client: String::new(),
        })
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.text)?;
        if !self.client.is_empty() {
            write!(f, " ({}", self.client)?;
            if !self.label.is_empty() {
                write!(f, ", {}", self.label)?;
            }
            write!(f, ")")?;
        }
        Ok(())
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Armed => write!(f, "transmitting is allowed"),
            Self::Disarmed => write!(f, "transmitting is off"),
            Self::NotArmed(why) => write!(f, "transmitting is off: {why}"),
            Self::Unarmed(m) => write!(f, "transmitting is off, not sent: {m}"),
            Self::Queued(m) => write!(f, "waiting: {m}"),
            Self::Changed(m) => write!(f, "changed: {m}"),
            Self::Unchanged(m, why) => write!(f, "not changed, {why}: {m}"),
            Self::Refused(m, why) => write!(f, "refused, {why}: {m}"),
            Self::Sending(m) => write!(f, "sending: {m}"),
            Self::Sent(m) => write!(f, "sent: {m}"),
            Self::Stopped(m, why) => write!(f, "stopped, {why}: {m}"),
        }
    }
}

enum Command {
    Arm(bool),
    Speed(SendSpeed),
    Send(Message),
    /// Give one request of a client another text.
    Change {
        client: String,
        id: String,
        text: String,
    },
    /// Stop one request of a client, or all of them when the id is empty.
    Stop {
        client: String,
        id: String,
    },
    StopAll(&'static str),
    LeaseEnded(u64),
    /// Leave once the queue is empty.
    Finish,
    Quit,
}

/// What became of requests, for the apps that asked.
type News = Arc<Mutex<Vec<MessageState>>>;

/// Hands commands to the keyer. Nothing here waits.
#[derive(Clone)]
pub(crate) struct Link(Channel<Command>, News);

impl Link {
    pub(crate) fn send(&self, message: Message) {
        let _ = self.0.send(Command::Send(message));
    }

    pub(crate) fn change(&self, client: String, id: String, text: String) {
        let _ = self.0.send(Command::Change { client, id, text });
    }

    pub(crate) fn stop(&self, client: &str, id: &str) {
        let _ = self.0.send(Command::Stop {
            client: client.into(),
            id: id.into(),
        });
    }

    /// What became of requests since the last call.
    pub(crate) fn news(&self) -> Vec<MessageState> {
        std::mem::take(&mut *self.1.lock())
    }

    pub(crate) fn lease_ended(&self, lease: u64) {
        let _ = self.0.send(Command::LeaseEnded(lease));
    }

    pub(crate) fn station_lost(&self) {
        let _ = self.0.send(Command::StopAll("the station went away"));
    }

    /// Arming was for the radio before.
    pub(crate) fn radio_changed(&self) {
        let _ = self.0.send(Command::StopAll("another radio was chosen"));
        let _ = self.0.send(Command::Arm(false));
    }
}

/// Sends CW while armed. Dropping it stops at once and unkeys.
pub struct Keyer {
    link: Link,
    thread: Option<JoinHandle<()>>,
}

impl Keyer {
    /// Start unarmed. `open` opens the tone output, each time the keyer is
    /// armed. `report` hears every [`Event`].
    ///
    /// # Errors
    ///
    /// A setting is out of range, or the thread could not start.
    pub fn start(
        config: KeyerConfig,
        source: Box<dyn Source>,
        open: impl FnMut() -> Result<Box<dyn ToneOut>, String> + Send + 'static,
        mut report: impl FnMut(Event) + Send + 'static,
    ) -> Result<Self, String> {
        config.speed.check().map_err(|err| err.to_string())?;
        if !(config.level > 0.0 && config.level <= 1.0) {
            return Err("the level must be above 0 and at most 1".into());
        }
        if !(100.0..=3_000.0).contains(&config.pitch_hz) {
            return Err("the pitch must be 100 to 3000 Hz".into());
        }
        let (tx, rx) = mpsc::channel();
        let news = News::default();
        let told = Arc::clone(&news);
        let report = move |event: Event| {
            told.lock().extend(event.state());
            report(event);
        };
        let thread = thread::Builder::new()
            .name("keyer".into())
            .spawn(move || {
                // Built here because a sound stream may not change threads.
                Worker {
                    config,
                    source,
                    open: Box::new(open),
                    report: Box::new(report),
                    rx,
                    out: None,
                    queue: VecDeque::new(),
                    seen: VecDeque::new(),
                    ending: false,
                    respeed: None,
                    retext: None,
                }
                .run();
            })
            .map_err(|err| err.to_string())?;
        Ok(Self {
            link: Link(tx, news),
            thread: Some(thread),
        })
    }

    pub(crate) fn link(&self) -> Link {
        self.link.clone()
    }

    /// Allow sending, or stop at once, drop what waits and forbid it.
    pub fn arm(&self, on: bool) {
        let _ = self.link.0.send(Command::Arm(on));
    }

    /// Speed from now on. The message being sent changes from its next
    /// character on, unless the slower speed would take longer than the
    /// transmitter was asked for. A later message can ask for its own.
    ///
    /// # Errors
    ///
    /// The speed is out of range.
    pub fn set_speed(&self, speed: SendSpeed) -> Result<(), String> {
        let speed = speed.check().map_err(|err| err.to_string())?;
        let _ = self.link.0.send(Command::Speed(speed));
        Ok(())
    }

    pub fn send(&self, message: Message) {
        self.link.send(message);
    }

    /// Give the message `id` of `client` the text `text` while it waits or is
    /// on the air. It keeps its text when what went out already is not the
    /// start of the new one, or when that would take longer than the
    /// transmitter was asked for.
    pub fn change(&self, client: &str, id: &str, text: &str) {
        self.link.change(client.into(), id.into(), text.into());
    }

    /// Stop at once and drop everything waiting.
    pub fn stop(&self) {
        let _ = self
            .link
            .0
            .send(Command::StopAll("stopped by the operator"));
    }

    /// Send what is waiting, then end.
    pub fn finish(mut self) {
        let _ = self.link.0.send(Command::Finish);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Keyer {
    fn drop(&mut self) {
        let _ = self.link.0.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Open = Box<dyn FnMut() -> Result<Box<dyn ToneOut>, String> + Send>;

struct Worker {
    config: KeyerConfig,
    source: Box<dyn Source>,
    open: Open,
    report: Box<dyn FnMut(Event) + Send>,
    rx: Receiver<Command>,
    /// The tone output. The keyer is armed while it is open.
    out: Option<Box<dyn ToneOut>>,
    queue: VecDeque<Message>,
    /// Client and id of requests already seen, newest last.
    seen: VecDeque<(String, String)>,
    ending: bool,
    /// The operator changed the speed while a message went out.
    respeed: Option<SendSpeed>,
    /// Another text was asked for while a message went out.
    retext: Option<String>,
}

/// When the last element ends, or none without any left.
fn last_edge(sender: &Sender) -> Option<Duration> {
    let rest = sender.clone().advance(u64::MAX);
    rest.into_iter().rev().find_map(|e| match e {
        SendEvent::Key { at_us, .. } => Some(Duration::from_micros(at_us)),
        _ => None,
    })
}

/// The message being sent.
struct Current<'a> {
    message: &'a mut Message,
    lease: Option<u64>,
}

impl Worker {
    fn run(&mut self) {
        loop {
            if let Some(mut message) = self.queue.pop_front() {
                let end = match self.send(&mut message) {
                    Ok(()) => Event::Sent(message),
                    Err(why) => Event::Stopped(message, why),
                };
                (self.report)(end);
                self.check_card();
            } else if self.ending {
                return;
            } else {
                match self.rx.recv() {
                    Ok(command) => {
                        self.handle(command, None);
                    }
                    Err(_) => return,
                }
            }
        }
    }

    /// A sound output that failed stays failed, so disarm. Arming again opens
    /// a new one.
    fn check_card(&mut self) {
        let fault = self.out.as_mut().and_then(|out| out.queued().err());
        if let Some(fault) = fault {
            self.out = None;
            self.clear("the sound output failed");
            (self.report)(Event::NotArmed(fault.to_string()));
        }
    }

    /// Everything asked since the last look. Returns why to stop the
    /// current message, if it should.
    fn look(&mut self, current: &Current<'_>) -> Option<String> {
        let mut stop = None;
        loop {
            match self.rx.try_recv() {
                Ok(command) => stop = self.handle(command, Some(current)).or(stop),
                Err(TryRecvError::Empty) => return stop,
                Err(TryRecvError::Disconnected) => {
                    self.ending = true;
                    return stop.or(Some("the keyer closed".into()));
                }
            }
        }
    }

    fn handle(&mut self, command: Command, current: Option<&Current<'_>>) -> Option<String> {
        match command {
            Command::Arm(true) => {
                if self.out.is_none() {
                    match (self.open)() {
                        Ok(out) => {
                            self.out = Some(out);
                            (self.report)(Event::Armed);
                        }
                        Err(why) => (self.report)(Event::NotArmed(why)),
                    }
                }
                None
            }
            Command::Arm(false) => {
                self.clear("transmitting was turned off");
                if self.out.take().is_some() {
                    (self.report)(Event::Disarmed);
                }
                Some("transmitting was turned off".into())
            }
            Command::Speed(speed) => {
                self.config.speed = speed;
                self.respeed = current.map(|_| speed);
                None
            }
            Command::Send(message) => {
                self.offer(message);
                None
            }
            // One that waits, or the one on the air. One that nobody knows is
            // over, and its sender has heard so.
            Command::Change { client, id, text } => {
                let hit = |m: &Message| !id.is_empty() && m.client == client && m.id == id;
                if current.is_some_and(|c| hit(c.message)) {
                    self.retext = Some(text);
                } else if let Some(at) = self.queue.iter().position(hit) {
                    // Its sender hears the text when it goes on the air.
                    let new = Message {
                        text,
                        ..self.queue[at].clone()
                    };
                    if self.check(&new).is_none() {
                        self.queue[at] = new;
                    }
                }
                None
            }
            Command::Stop { client, id } => {
                let hit = |m: &Message| m.client == client && (id.is_empty() || m.id == id);
                let why = format!("stopped by {client}");
                let (gone, kept) = self.queue.drain(..).partition(|m| hit(m));
                self.queue = kept;
                self.drop_all(gone, &why);
                current.is_some_and(|c| hit(c.message)).then_some(why)
            }
            Command::StopAll(why) => {
                self.clear(why);
                Some(why.into())
            }
            // Ours, not one given back before. Whoever took the
            // transmitter away did not mean the next message either.
            Command::LeaseEnded(lease) => {
                if current.and_then(|c| c.lease) != Some(lease) {
                    return None;
                }
                self.clear("the transmit lease ended");
                Some("the transmit lease ended".into())
            }
            Command::Finish => {
                self.ending = true;
                None
            }
            Command::Quit => {
                self.ending = true;
                self.clear("the keyer closed");
                Some("the keyer closed".into())
            }
        }
    }

    fn clear(&mut self, why: &str) {
        let gone = std::mem::take(&mut self.queue);
        self.drop_all(gone, why);
    }

    fn drop_all(&mut self, gone: VecDeque<Message>, why: &str) {
        for message in gone {
            (self.report)(Event::Stopped(message, why.into()));
        }
    }

    fn offer(&mut self, message: Message) {
        if !message.id.is_empty() {
            let key = (message.client.clone(), message.id.clone());
            if self.seen.contains(&key) {
                return;
            }
            self.seen.push_back(key);
            if self.seen.len() > REMEMBERED {
                self.seen.pop_front();
            }
        }
        if self.out.is_none() {
            (self.report)(Event::Unarmed(message));
            return;
        }
        let problem = if self.queue.len() >= QUEUE {
            Some("too many messages are waiting".to_string())
        } else {
            self.check(&message)
        };
        (self.report)(match problem {
            Some(why) => Event::Refused(message, why),
            None => {
                self.queue.push_back(message.clone());
                Event::Queued(message)
            }
        });
    }

    /// Why `message` cannot be sent as it is.
    fn check(&self, message: &Message) -> Option<String> {
        if message.text.chars().count() > MAX_TEXT {
            return Some(format!("longer than {MAX_TEXT} characters"));
        }
        self.plan(message).err()
    }

    /// Key timing for `message`, and how long the transmitter is keyed.
    fn plan(&self, message: &Message) -> Result<(Sender, Duration), String> {
        let speed = message
            .wpm
            .map_or(self.config.speed, |w| SendSpeed::standard(f32::from(w)));
        let mut sender = Sender::new(speed).map_err(|err| err.to_string())?;
        let lead = u64::try_from(self.config.lead.as_micros()).unwrap_or(u64::MAX / 2);
        sender
            .type_text(&message.text, lead)
            .map_err(|err| err.to_string())?;
        let last = last_edge(&sender).ok_or("there is nothing to send")?;
        let length = last + FALL + self.config.tail;
        if length > self.config.max_key {
            return Err(format!(
                "it takes {:.0} s and the limit is {} s",
                length.as_secs_f64().ceil(),
                self.config.max_key.as_secs()
            ));
        }
        Ok((sender, length))
    }

    /// Give what is left of a message the speed the operator just chose.
    /// Returns its new length. The speed stays when that would not fit into
    /// `most`, the time the transmitter was asked for.
    fn respeed(&mut self, sender: &mut Sender, most: Duration) -> Option<Duration> {
        let mut next = sender.clone();
        next.set_speed(self.respeed.take()?).ok()?;
        let length = last_edge(&next)? + FALL + self.config.tail;
        (length <= most).then(|| {
            *sender = next;
            length
        })
    }

    /// Give the message another text, when that was asked for. `now` is the time
    /// since its beginning. Returns its new length.
    fn retext(
        &mut self,
        sender: &mut Sender,
        current: &mut Current<'_>,
        now: Duration,
        most: Duration,
    ) -> Option<Duration> {
        let text = self.retext.take()?;
        let mut next = sender.clone();
        let new = Message {
            text,
            ..current.message.clone()
        };
        let mut length = Duration::ZERO;
        let why = match next.change_text(&current.message.text, &new.text) {
            _ if new.text.chars().count() > MAX_TEXT => {
                Some(format!("longer than {MAX_TEXT} characters"))
            }
            Err(err) => Some(err.to_string()),
            Ok(false) => Some("that part has been sent".into()),
            Ok(true) => {
                length = last_edge(&next).unwrap_or(now) + FALL + self.config.tail;
                (length > most).then(|| "it would take longer than the transmitter is keyed".into())
            }
        };
        if let Some(why) = why {
            (self.report)(Event::Unchanged(current.message.clone(), why));
            return None;
        }
        *sender = next;
        *current.message = new;
        (self.report)(Event::Changed(current.message.clone()));
        Some(length)
    }

    /// Take the transmitter, key once and play the message. Every way out
    /// unkeys and gives the lease back.
    fn send(&mut self, message: &mut Message) -> Result<(), String> {
        self.respeed = None;
        self.retext = None;
        let (sender, length) = self.plan(message)?;
        let max_key = self.config.max_key.min(length + KEY_MARGIN);
        let mut current = Current {
            message,
            lease: None,
        };
        // What a stopped message left in the sound card must not go on the air
        // with this one.
        let drained = Instant::now() + STALL;
        while self
            .out
            .as_mut()
            .ok_or("transmitting was turned off")?
            .queued()
            .map_err(|err| err.to_string())?
            > 0
        {
            if Instant::now() > drained {
                return Err("the sound card stopped".into());
            }
            thread::sleep(Duration::from_millis(2));
        }
        if let Some(why) = self.look(&current) {
            return Err(why);
        }
        let taken = self.source.take(max_key).map_err(|err| err.to_string())?;
        if taken.hold < length {
            return Err(format!(
                "the station allows {:.0} s and it takes {:.0} s",
                taken.hold.as_secs_f64(),
                length.as_secs_f64().ceil()
            ));
        }
        // Unkeying and a late start take a moment too.
        let most = max_key.min(taken.hold).saturating_sub(KEY_MARGIN / 4);
        current.lease = taken.lease;
        // Asking may have taken a while.
        if let Some(why) = self.look(&current) {
            return Err(why);
        }
        let guard = taken.switch.key().map_err(|err| err.to_string())?;
        (self.report)(Event::Sending(current.message.clone()));

        if self
            .out
            .as_mut()
            .ok_or("transmitting was turned off")?
            .key()
            .is_some()
        {
            let sent = self.close_and_open(sender, length, most, &mut current, &guard);
            // However it ended, the key opens before the radio is unkeyed.
            let opened = self.set_key(false);
            sent.and(opened)?;
            return guard.release().map_err(|err| err.to_string());
        }
        let rate = self
            .out
            .as_ref()
            .ok_or("transmitting was turned off")?
            .rate();
        let mut tone = Tone::new(sender, rate, self.config.pitch_hz, self.config.level);
        let samples = |s: f64| (s * f64::from(rate)).ceil() as usize;
        let mut whole = samples(length.as_secs_f64());
        let mut left = whole;
        let ahead = samples(AHEAD_S);
        let mut block = vec![0.0f32; samples(BLOCK_S)];
        let (mut before, mut moved) = (0, Instant::now());
        loop {
            if let Some(why) = self.look(&current) {
                return Err(why);
            }
            if !guard.holds() {
                return Err("the transmit time limit".into());
            }
            let done = whole - left;
            let now = Duration::from_secs_f64(done as f64 / f64::from(rate));
            let faster = self.respeed(tone.sender(), most);
            if let Some(length) = self
                .retext(tone.sender(), &mut current, now, most)
                .or(faster)
            {
                whole = samples(length.as_secs_f64()).max(done);
                left = whole - done;
            }
            let out = self.out.as_mut().ok_or("transmitting was turned off")?;
            let queued = out.queued().map_err(|err| err.to_string())?;
            if left == 0 && queued == 0 {
                break;
            }
            if left > 0 && queued < ahead {
                let n = left.min(block.len());
                tone.fill(&mut block[..n]);
                out.write(&block[..n]).map_err(|err| err.to_string())?;
                left -= n;
                (before, moved) = (queued + n, Instant::now());
                continue;
            }
            if queued != before {
                (before, moved) = (queued, Instant::now());
            } else if moved.elapsed() > STALL {
                return Err("the sound card stopped".into());
            }
            thread::sleep(Duration::from_millis(2));
        }
        guard.release().map_err(|err| err.to_string())
    }

    /// Disarming drops the output, and that opens the key.
    fn set_key(&mut self, down: bool) -> Result<(), String> {
        match self.out.as_mut().and_then(|out| out.key()) {
            Some(key) => key.set(down).map_err(|err| err.to_string()),
            None if down => Err("transmitting was turned off".into()),
            None => Ok(()),
        }
    }

    /// Send `sender` with the radio's key, by the clock.
    fn close_and_open(
        &mut self,
        mut sender: Sender,
        mut length: Duration,
        most: Duration,
        current: &mut Current<'_>,
        guard: &KeyGuard,
    ) -> Result<(), String> {
        // What is to come, soonest first. `None` is the end of the message.
        let ahead = |sender: &Sender, length: Duration| -> VecDeque<(Duration, Option<bool>)> {
            let rest = sender.clone().advance(u64::MAX).into_iter();
            rest.filter_map(|e| match e {
                SendEvent::Key { at_us, down } => Some((Duration::from_micros(at_us), Some(down))),
                _ => None,
            })
            .chain([(length, None)])
            .collect()
        };
        let mut start = Instant::now();
        let mut moves = ahead(&sender, length);
        while let Some(&(mut at, mut down)) = moves.front() {
            loop {
                if let Some(why) = self.look(current) {
                    return Err(why);
                }
                if !guard.holds() {
                    return Err("the transmit time limit".into());
                }
                let faster = self.respeed(&mut sender, most);
                let changed = self.retext(&mut sender, current, start.elapsed(), most);
                if let Some(new) = changed.or(faster) {
                    length = new;
                    moves = ahead(&sender, length);
                    if let Some(first) = moves.front() {
                        (at, down) = *first;
                    }
                }
                let left = (start + at).saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                thread::sleep(left.min(Duration::from_millis(2)));
            }
            if let Some(down) = down {
                self.set_key(down)?;
                let done = u64::try_from(at.as_micros()).unwrap_or(u64::MAX);
                sender.advance(done);
            }
            moves.pop_front();
            let late = (start + at).elapsed();
            if late > LATE {
                start += late;
            }
        }
        // The watch on the line may have opened the key.
        let out = self.out.as_mut().ok_or("transmitting was turned off")?;
        out.queued().map(drop).map_err(|err| err.to_string())
    }
}
