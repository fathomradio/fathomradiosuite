//! `fathomdigital mail`: APRS messages in a local inbox and outbox.
//!
//! Queueing, listing and listening send nothing. `send` and `ack` hand one
//! frame to a KISS TNC on loopback, which keys its own radio. Each is one
//! operator action. Nothing is ever sent again or acknowledged by itself.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fathomdigital_modes::packet::mailbox::{Change, Mailbox, State};
use fathomdigital_modes::packet::{kiss, Frame, Receiver};
use fathomdigital_rig::{default_kiss, TncEndpoint, TncKind};

use crate::keyboard::io_err;
use crate::packet::now_ms;

pub const USAGE: &str = "\
usage: fathomdigital mail list
       fathomdigital mail queue TO TEXT
       fathomdigital mail listen --call CALL [--kiss 127.0.0.1:8302] [--seconds N]
       fathomdigital mail send NUMBER --call CALL --kiss ADDR [--path WIDE1-1] [--wait 30]
       fathomdigital mail ack NUMBER --kiss ADDR [--path WIDE1-1]
       every mail command takes [--file MAILBOX.json]
";

const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Options {
    words: Vec<String>,
    call: Option<String>,
    kiss: Option<TncEndpoint>,
    path: Vec<String>,
    seconds: Option<u64>,
    wait: Option<u64>,
    file: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            options.words.push(arg.clone());
            continue;
        }
        let value = args.next().ok_or(USAGE)?;
        let number = || {
            value
                .parse::<u64>()
                .map_err(|_| format!("{arg}: {value} is not a number"))
        };
        match arg.as_str() {
            "--call" => options.call = Some(value.to_ascii_uppercase()),
            "--kiss" => {
                let tnc = TncEndpoint::parse(TncKind::Kiss, value, false);
                options.kiss = Some(tnc.map_err(|e| e.to_string())?);
            }
            "--path" => options.path = value.split(',').map(str::to_ascii_uppercase).collect(),
            "--seconds" => options.seconds = Some(number()?),
            "--wait" => options.wait = Some(number()?),
            "--file" => options.file = Some(value.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(options)
}

/// `mail COMMAND`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let options = parse(args)?;
    let store = Store::new(options.file.clone())?;
    let words: Vec<&str> = options.words.iter().map(String::as_str).collect();
    let number = |text: &str| text.parse::<u32>().map_err(|_| USAGE.to_string());
    match words.as_slice() {
        ["list"] => list(&store.read()?, out),
        ["queue", to, text] => {
            let number = store.change(|mailbox| mailbox.queue(to, text))?;
            writeln!(out, "queued message {number}; nothing was sent").map_err(io_err)
        }
        ["listen"] => {
            let call = options.call.as_deref().ok_or(USAGE)?;
            let tnc = options.kiss.unwrap_or_else(default_kiss);
            let stream = connect(tnc)?;
            writeln!(out, "listening at {} for {call}; receive only", tnc.addr).map_err(io_err)?;
            let limit = options.seconds.map(Duration::from_secs);
            watch(stream, &store, call, limit, None, out)
        }
        ["send", n] => send(&store, number(n)?, &options, out),
        ["ack", n] => acknowledge(&store, number(n)?, &options, out),
        _ => Err(USAGE.into()),
    }
}

fn send(store: &Store, number: u32, options: &Options, out: &mut dyn Write) -> Result<(), String> {
    let (Some(call), Some(tnc)) = (options.call.as_deref(), options.kiss) else {
        return Err(USAGE.into());
    };
    // Without a TNC the message stays queued.
    let mut stream = connect(tnc)?;
    let path: Vec<&str> = options.path.iter().map(String::as_str).collect();
    // Saved before the first byte leaves, so a crash cannot hide a transmission.
    let frame = store.change(|mailbox| mailbox.start(number, call, &path, now_ms()))?;
    let result = hand_over(&mut stream, &frame);
    store.change(|mailbox| mailbox.handed_over(number, result.clone(), now_ms()))?;
    result?;
    writeln!(out, "message {number} handed to the TNC at {}", tnc.addr).map_err(io_err)?;
    let wait = Duration::from_secs(options.wait.unwrap_or(30));
    watch(stream, store, call, Some(wait), Some(number), out)?;
    let mailbox = store.read()?;
    let state = mailbox.outbox.iter().rev().find(|m| m.number == number);
    match state.map(|message| &message.state) {
        Some(State::Sent { .. }) => {
            writeln!(out, "no answer yet; `mail listen` will notice one").map_err(io_err)
        }
        _ => Ok(()),
    }
}

fn acknowledge(
    store: &Store,
    number: u32,
    options: &Options,
    out: &mut dyn Write,
) -> Result<(), String> {
    let tnc = options.kiss.ok_or(USAGE)?;
    let path: Vec<&str> = options.path.iter().map(String::as_str).collect();
    let frame = store
        .read()?
        .acknowledgement(number, &path)
        .map_err(|e| e.to_string())?;
    hand_over(&mut connect(tnc)?, &frame)?;
    store.change(|mailbox| {
        mailbox.acknowledged(number);
        Ok::<_, String>(())
    })?;
    writeln!(out, "acknowledgement of {number} handed to the TNC").map_err(io_err)
}

fn connect(tnc: TncEndpoint) -> Result<TcpStream, String> {
    let why = |e: io::Error| format!("KISS TNC at {}: {e}", tnc.addr);
    let stream = TcpStream::connect_timeout(&tnc.addr, TIMEOUT).map_err(why)?;
    stream.set_write_timeout(Some(TIMEOUT)).map_err(why)?;
    let poll = Some(Duration::from_millis(250));
    stream.set_read_timeout(poll).map_err(why)?;
    Ok(stream)
}

fn hand_over(stream: &mut TcpStream, frame: &Frame) -> Result<(), String> {
    stream
        .write_all(&kiss::encode(0, kiss::DATA, &frame.encode()))
        .map_err(|e| format!("the TNC did not take it: {e}"))
}

/// Take in what the TNC hears until `limit`, or until `awaited` is answered.
fn watch(
    mut stream: TcpStream,
    store: &Store,
    call: &str,
    limit: Option<Duration>,
    awaited: Option<u32>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let started = Instant::now();
    let mut receiver = Receiver::new();
    let mut buffer = [0; 4096];
    while limit.is_none_or(|limit| started.elapsed() < limit) {
        let read = match stream.read(&mut buffer) {
            Ok(0) => return writeln!(out, "the TNC closed the connection").map_err(io_err),
            Ok(read) => read,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                0
            }
            Err(e) => return Err(format!("KISS TNC: {e}")),
        };
        let now = now_ms();
        let mut changes = Vec::new();
        let mut reports = receiver.push(&buffer[..read], now);
        // Files are touched only when something can have changed.
        let due = |mailbox: &Mailbox| !mailbox.clone().expire(now).is_empty();
        if reports.is_empty() && !due(&store.read()?) {
            continue;
        }
        let mailbox = store.change(|mailbox| {
            for number in mailbox.expire(now) {
                changes.push(format!("message {number} expired without an answer"));
            }
            for report in reports.drain(..).flatten() {
                match mailbox.receive(&report, call) {
                    Some(Change::New(n)) => {
                        let message = mailbox.inbox.last().expect("just added");
                        changes.push(format!("{n} from {}: {}", message.from, message.text));
                    }
                    Some(Change::Again(n)) => changes.push(format!("{n} was sent again")),
                    Some(Change::Acknowledged(n)) => {
                        changes.push(format!("message {n} acknowledged"));
                    }
                    Some(Change::Rejected(n)) => changes.push(format!("message {n} rejected")),
                    None => {}
                }
            }
            Ok::<_, String>(mailbox.clone())
        })?;
        for change in changes {
            writeln!(out, "{change}").map_err(io_err)?;
        }
        let answered = |number| {
            let message = mailbox.outbox.iter().rev().find(|m| m.number == number);
            message.is_none_or(|m| !matches!(m.state, State::Sent { .. }))
        };
        if awaited.is_some_and(answered) {
            return Ok(());
        }
    }
    Ok(())
}

fn list(mailbox: &Mailbox, out: &mut dyn Write) -> Result<(), String> {
    writeln!(out, "inbox").map_err(io_err)?;
    for message in &mailbox.inbox {
        let note = match (&message.id, message.acknowledged) {
            (None, _) => "",
            (Some(_), 0) => "\tnot acknowledged",
            (Some(_), _) => "\tacknowledged",
        };
        writeln!(
            out,
            "{}\tfrom {}\t{}{note}",
            message.number, message.from, message.text
        )
        .map_err(io_err)?;
    }
    writeln!(out, "outbox").map_err(io_err)?;
    for message in &mailbox.outbox {
        let state = match &message.state {
            State::Queued => "queued".to_string(),
            State::Sending { .. } => "cut off while sending; it may have gone out".into(),
            State::Sent { .. } => "sent".into(),
            State::Acknowledged { .. } => "acknowledged".into(),
            State::Expired { .. } => "expired".into(),
            State::Failed { why, .. } => format!("failed: {why}"),
        };
        writeln!(
            out,
            "{}\tto {}\t{}\t{state}",
            message.number, message.to, message.text
        )
        .map_err(io_err)?;
    }
    Ok(())
}

/// The mailbox file. Each change is a read and a write under one lock, so two
/// commands can run at once.
struct Store {
    file: PathBuf,
}

impl Store {
    fn new(file: Option<PathBuf>) -> Result<Self, String> {
        let file = file
            .or_else(|| Some(data_dir()?.join("fathomdigital").join("mail.json")))
            .ok_or("no home directory; name the mailbox with --file")?;
        Ok(Self { file })
    }

    fn read(&self) -> Result<Mailbox, String> {
        match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("{} is not a mailbox: {e}", self.file.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Mailbox::default()),
            Err(e) => Err(self.why(&e)),
        }
    }

    /// Change the mailbox and save it. Nothing is saved when `change` fails.
    fn change<T, E: ToString>(
        &self,
        change: impl FnOnce(&mut Mailbox) -> Result<T, E>,
    ) -> Result<T, String> {
        if let Some(dir) = self.file.parent().filter(|dir| *dir != Path::new("")) {
            fs::create_dir_all(dir).map_err(|e| self.why(&e))?;
        }
        let lock = File::create(self.beside("lock")).map_err(|e| self.why(&e))?;
        lock.lock().map_err(|e| self.why(&e))?;
        let mut mailbox = self.read()?;
        let result = change(&mut mailbox).map_err(|e| e.to_string())?;
        // A whole new file replaces the old one, so a crash leaves one of them.
        let fresh = self.beside("new");
        let bytes = serde_json::to_vec_pretty(&mailbox).map_err(|e| e.to_string())?;
        File::create(&fresh)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&fresh, &self.file))
            .map_err(|e| self.why(&e))?;
        Ok(result)
    }

    fn beside(&self, extension: &str) -> PathBuf {
        let mut name = self.file.clone().into_os_string();
        name.push(".");
        name.push(extension);
        name.into()
    }

    fn why(&self, error: &io::Error) -> String {
        format!("{}: {error}", self.file.display())
    }
}

fn data_dir() -> Option<PathBuf> {
    let dir = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    dir("XDG_DATA_HOME")
        .or_else(|| dir("APPDATA"))
        .or_else(|| Some(dir("HOME")?.join(".local").join("share")))
}
