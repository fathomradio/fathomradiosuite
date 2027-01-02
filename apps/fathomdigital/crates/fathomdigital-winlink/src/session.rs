//! One session with a gateway: log in, hand over what waits, take what is
//! there, and hang up. Or one with another station, called or calling, which
//! gets only the messages for itself.
//!
//! The commands and blocks are those of the FBB forwarding protocol, version 1
//! ("Protocole utilise pour le forward automatique", F6FBB), with the changes
//! of the Winlink Open B2F specification (<https://winlink.org/B2F>). What the
//! two leave open follows wl2k-go, Copyright (c) 2014-2017 Martin Hebnes
//! Pedersen (LA5NTA), under the MIT License: the order of the lines at the
//! start, and that the next command of the other side confirms a message.
//!
//! The two sides take turns. In its turn a side offers up to five messages,
//! hears which are wanted, and sends those. `FF` says that it has none, and
//! `FQ` that neither side has any.

use serde::Deserialize;

use crate::lzhuf;
use crate::message::Message;
use crate::wire::Wire;
use crate::{login, words};

const SOH: u8 = 1;
const STX: u8 = 2;
const EOT: u8 = 4;
/// Lines before the first command, at most.
const MOST_LINES: usize = 50;
/// Messages offered in one turn.
const MOST_OFFERS: usize = 5;
/// The data of a block, as the network's own description has it.
const BLOCK: usize = 250;
/// The CRC and the length, sent again when a message goes on from its middle.
const TOP: usize = 6;
/// The protocol counts places in a packed message in six digits.
pub const MAX_PACKED: usize = 999_999;
/// The longest message taken once it is unpacked.
const MAX_MESSAGE: usize = 16 << 20;

/// A message that waits to go out.
#[derive(Clone, Debug)]
pub struct Outgoing {
    pub id: String,
    pub subject: String,
    pub size: usize,
    pub packed: Vec<u8>,
}

impl Outgoing {
    /// # Errors
    ///
    /// The message does not fit the format, or is too long.
    pub fn new(message: &Message) -> Result<Self, String> {
        let bytes = message.encode()?;
        let packed = lzhuf::compress(&bytes);
        if packed.len() > MAX_PACKED {
            return Err("the message is too long, even when compressed".into());
        }
        Ok(Self {
            id: message.id.clone(),
            subject: message.subject.clone(),
            size: bytes.len(),
            packed,
        })
    }

    /// The name in front of its blocks: 1 to 80 letters of ASCII.
    fn title(&self) -> String {
        let plain = |c: char| if c.is_ascii_graphic() { c } else { ' ' };
        let title: String = self.subject.chars().map(plain).take(80).collect();
        match title.trim() {
            "" => "No title".into(),
            title => title.into(),
        }
    }
}

/// What became of a message that was offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// The gateway has it.
    Taken,
    /// It wants it another time.
    Later,
    /// It does not want it.
    Refused,
}

/// Where the messages come from and go to.
pub trait Post {
    /// What waits to go out: all of it, or only what is for one station.
    fn outgoing(&mut self, only: Option<&str>) -> Result<Vec<Outgoing>, String>;
    fn fate(&mut self, id: &str, fate: Fate) -> Result<(), String>;
    /// Whether the message `id` came before.
    fn has(&mut self, id: &str) -> Result<bool, String>;
    /// Keep a message. The gateway forgets it once this returns `Ok`.
    fn keep(&mut self, id: &str, title: &str, bytes: &[u8]) -> Result<(), String>;
    /// What goes on now, and how many bytes of how many.
    fn show(&mut self, doing: &str, done: usize, total: usize);
}

/// A call or a tactical address that messages go to. It holds a password, so
/// it has no `Debug`.
#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub call: String,
    #[serde(default)]
    pub password: Option<String>,
}

impl Account {
    fn answer(&self, challenge: &str) -> Option<String> {
        let password = self.password.as_deref().filter(|p| !p.is_empty())?;
        Some(login::answer(challenge, password))
    }
}

/// Who calls, and whom.
#[derive(Clone)]
pub struct Caller {
    /// The one that logs in.
    pub own: Account,
    /// Others whose messages are fetched too.
    pub also: Vec<Account>,
    pub to: String,
    /// `to` is no gateway and passes nothing on.
    pub peer: bool,
}

/// What this program is and can do.
fn features() -> String {
    format!("[FathomDigital-{}-B2FHM$]", fathomdigital_core::version())
}

/// Whether `line` lists features, and then whether B2 is among them.
fn knows_b2(line: &str) -> Option<bool> {
    let inside = line.strip_prefix('[')?.strip_suffix(']')?;
    let features = inside.rsplit('-').next().unwrap_or_default();
    Some(features.to_ascii_uppercase().contains("B2"))
}

impl Caller {
    /// The lines that say who is here and prove it.
    fn hello(&self, challenge: Option<&str>) -> Result<String, String> {
        let mut lines = format!(";FW: {}", self.own.call);
        for one in &self.also {
            // Each has its own answer to the same challenge. A gateway may let
            // a tactical address pass without.
            match challenge.and_then(|c| one.answer(c)) {
                Some(answer) => lines += &format!(" {}|{answer}", one.call),
                None => lines += &format!(" {}", one.call),
            }
        }
        lines += &format!("\r{}\r", features());
        if let Some(challenge) = challenge {
            let answer = self.own.answer(challenge);
            let answer = answer.ok_or("the gateway asks for the password of your account")?;
            lines += &format!(";PR: {answer}\r");
        }
        Ok(format!("{lines}; {} DE {}", self.to, self.own.call))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub sent: usize,
    pub received: usize,
    /// Offered to us and left there.
    pub left: usize,
}

/// A message offered by the other side.
struct Offer {
    id: String,
    packed: usize,
    answer: char,
}

fn offer(line: &str) -> Result<Offer, String> {
    let odd = || format!("the other station offered a message in an unknown way: {line}");
    let words: Vec<&str> = line.split_whitespace().collect();
    // FC, kind, ID, length, packed length.
    if !line.starts_with("FC") {
        // The older kinds have the ID in the sixth place. They are left there.
        return Ok(Offer {
            id: (*words.get(5).ok_or_else(odd)?).into(),
            packed: 0,
            answer: '=',
        });
    }
    let [_, _, id, size, packed, ..] = words[..] else {
        return Err(odd());
    };
    let number = |text: &str| text.parse::<usize>().map_err(|_| odd());
    let (size, packed) = (number(size)?, number(packed)?);
    let fits = size <= MAX_MESSAGE && packed <= MAX_PACKED;
    Ok(Offer {
        id: id.into(),
        packed,
        answer: if fits { '+' } else { '=' },
    })
}

/// The letter that ends a list of commands: their sum becomes zero with it.
fn checksum<'a>(bytes: impl IntoIterator<Item = &'a u8>) -> u8 {
    let sum = |sum: u8, byte: &u8| sum.wrapping_add(*byte);
    bytes.into_iter().fold(0, sum).wrapping_neg()
}

/// The answers to `count` offers, each with the place to start from.
fn answers(line: &str, count: usize) -> Option<Vec<(Fate, usize)>> {
    let mut rest = line.strip_prefix("FS")?.trim();
    let mut answers = Vec::new();
    while let Some(letter) = rest.chars().next() {
        rest = &rest[letter.len_utf8()..];
        answers.push(match letter.to_ascii_uppercase() {
            // "H" is taken too, and a person looks at it there.
            '+' | 'Y' | 'H' => (Fate::Taken, 0),
            '!' | 'A' => {
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                let place = rest[..digits].parse().ok()?;
                rest = &rest[digits..];
                (Fate::Taken, place)
            }
            // The gateway has it already.
            '-' | 'N' => (Fate::Taken, usize::MAX),
            '=' | 'L' => (Fate::Later, 0),
            'R' | 'E' => (Fate::Refused, 0),
            _ => return None,
        });
    }
    (answers.len() == count).then_some(answers)
}

struct Session<'a, 'b, P> {
    wire: &'a mut Wire<'b>,
    post: &'a mut P,
    summary: Summary,
    /// What still waits to be offered. Each is offered once in a session.
    waiting: Vec<Outgoing>,
    /// Sent, and not confirmed yet.
    unsure: Vec<String>,
    /// A command that came before its turn. It is still the wire's last line.
    early: Option<String>,
}

impl<P: Post> Session<'_, '_, P> {
    /// The next line that is no remark.
    fn command(&mut self) -> Result<String, String> {
        if let Some(line) = self.early.take() {
            return Ok(line);
        }
        loop {
            let line = self.wire.line()?;
            if line.starts_with("***") {
                self.wire.over = true;
                return Err(format!("the other station ended the session: {line}"));
            }
            if !line.starts_with(';') {
                return Ok(line);
            }
        }
    }

    /// Everything up to the gateway's prompt, and the lines that answer it.
    fn begin(&mut self, caller: &Caller) -> Result<(), String> {
        self.post.show("logging in", 0, 0);
        let (mut knows, mut challenge) = (None, None);
        loop {
            let line = self.wire.line()?;
            if let Some(b2) = knows_b2(&line) {
                knows = Some(b2);
            } else if let Some(code) = line.strip_prefix(";PQ:") {
                challenge = Some(code.trim().to_string());
            } else if line.ends_with('>') && knows.is_some() {
                // The prompt of a node on the way has no list of features
                // before it.
                break;
            }
        }
        if knows != Some(true) {
            return Err("the other station does not know Winlink messages".into());
        }
        self.wire.say(&caller.hello(challenge.as_deref())?)
    }

    /// Greet `other`, which called, and hear what it is, up to its first
    /// command.
    fn greet(&mut self, call: &str, other: &str) -> Result<(), String> {
        self.post.show(&format!("{other} called"), 0, 0);
        self.wire
            .say(&format!("{}\r; {other} DE {call}>", features()))?;
        let mut knows = None;
        for _ in 0..MOST_LINES {
            let line = self.command()?;
            match knows_b2(&line) {
                Some(b2) => knows = Some(b2),
                None if knows.is_some() && line.starts_with('F') => {
                    if knows != Some(true) {
                        break;
                    }
                    self.early = Some(line);
                    return Ok(());
                }
                None => {}
            }
        }
        Err("the other station does not know Winlink messages".into())
    }

    /// The turns, until both sides are done. The station that called is first.
    fn turns(&mut self, mut ours: bool) -> Result<(), String> {
        let (mut none, mut turns) = (false, 0);
        loop {
            if ours {
                if self.give(none)? {
                    return Ok(());
                }
            } else {
                let finished = turns > 0 && self.waiting.is_empty();
                if self.take(&mut none, finished)? {
                    return Ok(());
                }
                turns += 1;
            }
            ours = !ours;
        }
    }

    /// Our turn. True when both sides are done.
    fn give(&mut self, they_have_none: bool) -> Result<bool, String> {
        if self.waiting.is_empty() {
            self.wire.say(if they_have_none { "FQ" } else { "FF" })?;
            return Ok(they_have_none);
        }
        let count = self.waiting.len().min(MOST_OFFERS);
        let batch: Vec<Outgoing> = self.waiting.drain(..count).collect();
        let mut lines = String::new();
        for m in &batch {
            lines += &format!("FC EM {} {} {} 0\r", m.id, m.size, m.packed.len());
        }
        let sum = checksum(lines.as_bytes());
        self.wire.say(&format!("{lines}F> {sum:02X}"))?;
        let line = self.command()?;
        let answers = answers(&line, batch.len())
            .ok_or_else(|| format!("the answer to our offer makes no sense: {line}"))?;
        for (message, (fate, place)) in batch.iter().zip(answers) {
            match (fate, place) {
                (Fate::Taken, usize::MAX) => {
                    self.post.fate(&message.id, fate)?;
                    self.summary.sent += 1;
                }
                (Fate::Taken, place) => {
                    self.send(message, place)?;
                    self.unsure.push(message.id.clone());
                }
                _ => self.post.fate(&message.id, fate)?,
            }
        }
        Ok(false)
    }

    fn send(&mut self, message: &Outgoing, place: usize) -> Result<(), String> {
        let title = message.title();
        let digits = place.to_string();
        let mut head = vec![SOH, (title.len() + digits.len() + 2) as u8];
        head.extend(title.as_bytes());
        head.push(0);
        head.extend(digits.as_bytes());
        head.push(0);
        self.wire.write(&head)?;
        let (top, rest) = if place == 0 {
            (&[][..], &message.packed[..])
        } else {
            // The first bytes always go, then the rest from the place asked for.
            let rest = message.packed.get(TOP + place..);
            let rest = rest.ok_or("the other station asked for a part that does not exist")?;
            (&message.packed[..TOP], rest)
        };
        let total = top.len() + rest.len();
        let doing = format!("sending {title}");
        let mut done = 0;
        for block in top.chunks(BLOCK).chain(rest.chunks(BLOCK)) {
            self.post.show(&doing, done, total);
            let mut bytes = vec![STX, block.len() as u8];
            bytes.extend(block);
            self.wire.write(&bytes)?;
            done += block.len();
        }
        self.post.show(&doing, total, total);
        self.wire.write(&[EOT, checksum(top.iter().chain(rest))])
    }

    /// Their turn. True when they hung up, and false when it is our turn.
    /// `none` becomes whether they said that they have nothing.
    /// `finished` is that we have nothing more either, after a turn of theirs.
    fn take(&mut self, none: &mut bool, finished: bool) -> Result<bool, String> {
        let (mut offers, mut sum) = (Vec::<Offer>::new(), Vec::new());
        self.post.show("waiting for the other station", 0, 0);
        loop {
            let line = match self.command() {
                // Its last word can get lost when it hangs up right after it.
                Err(_) if finished && self.wire.hung_up && offers.is_empty() => return Ok(true),
                line => line?,
            };
            let known = ["FA", "FB", "FC", "FF", "FQ", "F>"];
            if !line.get(..2).is_some_and(|c| known.contains(&c)) {
                return Err(format!("the other station said something unknown: {line}"));
            }
            // Any command says that what we sent arrived.
            for id in std::mem::take(&mut self.unsure) {
                self.post.fate(&id, Fate::Taken)?;
                self.summary.sent += 1;
            }
            match &line[..2] {
                "FF" => {
                    *none = true;
                    return Ok(false);
                }
                "FQ" => return Ok(true),
                "F>" => {
                    let said = line[2..].trim();
                    let ours = checksum(&sum);
                    if !said.is_empty() && u8::from_str_radix(said, 16) != Ok(ours) {
                        return Err("the list of messages was damaged".into());
                    }
                    break;
                }
                _ => {
                    sum.extend(self.wire.raw());
                    sum.push(b'\r');
                    offers.push(offer(&line)?);
                    if offers.len() > 100 {
                        return Err("the other station offers messages without an end".into());
                    }
                }
            }
        }
        *none = offers.is_empty();
        if offers.is_empty() {
            return Ok(false);
        }
        for at in 0..offers.len() {
            let (before, this) = offers.split_at_mut(at);
            let this = &mut this[0];
            if this.answer == '+' {
                // One that is offered twice at once may still fail the first
                // time, so the second is left for later.
                let twice = before.iter().any(|o| o.id == this.id);
                if twice {
                    this.answer = '=';
                } else if self.post.has(&this.id)? {
                    this.answer = '-';
                }
            }
        }
        let line: String = offers.iter().map(|o| o.answer).collect();
        self.summary.left += line.matches('=').count();
        self.wire.say(&format!("FS {line}"))?;
        for offer in offers.iter().filter(|o| o.answer == '+') {
            let (title, packed) = self.receive(offer)?;
            let bytes = lzhuf::expand(&packed, MAX_MESSAGE)
                .map_err(|why| format!("message {} was damaged: {why}", offer.id))?;
            self.post.keep(&offer.id, &title, &bytes)?;
            self.summary.received += 1;
        }
        Ok(false)
    }

    /// The title and the packed bytes of one message.
    fn receive(&mut self, offer: &Offer) -> Result<(String, Vec<u8>), String> {
        let damaged = || format!("message {} did not arrive whole", offer.id);
        match self.wire.byte()? {
            SOH => {}
            // A line in place of the message says why there is none.
            b'*' => {
                let why = self.wire.line()?;
                self.wire.over = true;
                return Err(format!("the other station ended the session: {why}"));
            }
            _ => return Err(damaged()),
        }
        let length = usize::from(self.wire.byte()?);
        let head = self.wire.bytes(length)?;
        let mut parts = head.split(|b| *b == 0);
        let (title, place) = (parts.next(), parts.next());
        if place != Some(b"0") {
            return Err(damaged());
        }
        let title = words::from_header(title.unwrap_or_default());
        let doing = format!("receiving {title}");
        let mut packed = Vec::new();
        loop {
            self.post.show(&doing, packed.len(), offer.packed);
            match self.wire.byte()? {
                STX => {
                    let count = match self.wire.byte()? {
                        0 => 256,
                        count => usize::from(count),
                    };
                    packed.extend(self.wire.bytes(count)?);
                    if packed.len() > offer.packed {
                        return Err(damaged());
                    }
                }
                EOT => {
                    let sum = self.wire.byte()?;
                    let whole = packed.len() == offer.packed && sum == checksum(&packed);
                    return if whole {
                        Ok((title, packed))
                    } else {
                        Err(damaged())
                    };
                }
                _ => return Err(damaged()),
            }
        }
    }
}

/// Do one whole session as the calling station, and hang up.
///
/// # Errors
///
/// It broke off. What was confirmed until then stays so, and the rest waits
/// for another time.
pub fn run<P: Post>(
    wire: Wire<'_>,
    caller: &Caller,
    post: &mut P,
) -> (Summary, Result<(), String>) {
    let only = caller.peer.then_some(caller.to.as_str());
    exchange(wire, post, only, |session| {
        session.begin(caller)?;
        session.turns(true)
    })
}

/// Do one whole session with `other`, which called, and hang up. It gets only
/// the messages for itself.
///
/// # Errors
///
/// As for [`run`].
pub fn answer<P: Post>(
    wire: Wire<'_>,
    call: &str,
    other: &str,
    post: &mut P,
) -> (Summary, Result<(), String>) {
    exchange(wire, post, Some(other), |session| {
        session.greet(call, other)?;
        session.turns(false)
    })
}

fn exchange<'b, P: Post>(
    mut wire: Wire<'b>,
    post: &mut P,
    only: Option<&str>,
    talk: impl FnOnce(&mut Session<'_, 'b, P>) -> Result<(), String>,
) -> (Summary, Result<(), String>) {
    let waiting = match post.outgoing(only) {
        Ok(waiting) => waiting,
        Err(why) => return (Summary::default(), Err(why)),
    };
    let mut session = Session {
        wire: &mut wire,
        post,
        summary: Summary::default(),
        waiting,
        unsure: Vec::new(),
        early: None,
    };
    let done = talk(&mut session);
    let summary = session.summary;
    if done.is_err() {
        // The reason stays here: it can name a file of this computer.
        if wire.over || wire.say("*** Error, disconnecting").is_err() {
            return (summary, done);
        }
    }
    wire.finish();
    (summary, done)
}
