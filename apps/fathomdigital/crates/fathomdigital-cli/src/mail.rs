//! `fathomdigital mail`: APRS messages in a local inbox and outbox.
//!
//! Queueing, listing and listening send nothing. `send` and `ack` hand one
//! frame to a KISS TNC on loopback, which keys its own radio. Each is one
//! operator action. Nothing is ever sent again or acknowledged by itself.

use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use fathomdigital_core::store::Store;
use fathomdigital_modes::packet::mailbox::{Mailbox, State};
use fathomdigital_rig::{default_kiss, TncEndpoint, TncKind};
use fathomdigital_server::mail::{self, connect, Listener, Teller, CLOSED};

use crate::keyboard::io_err;

pub const USAGE: &str = "\
usage: fathomdigital mail list
       fathomdigital mail queue TO TEXT
       fathomdigital mail listen --call CALL [--kiss 127.0.0.1:8302] [--seconds N]
       fathomdigital mail send NUMBER --call CALL --kiss ADDR [--path WIDE1-1] [--wait 30]
       fathomdigital mail ack NUMBER --kiss ADDR [--path WIDE1-1]
       every mail command takes [--file MAILBOX.json]
";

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
    let store = Store::<Mailbox>::new(options.file.clone(), "mail.json")?;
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
            let stream = connect(tnc.addr)?;
            writeln!(out, "listening at {} for {call}; receive only", tnc.addr).map_err(io_err)?;
            let limit = options.seconds.map(Duration::from_secs);
            watch(stream, &store, call, limit, None, &mut teller(&store)?, out)
        }
        ["send", n] => send(&store, number(n)?, &options, out),
        ["ack", n] => acknowledge(&store, number(n)?, &options, out),
        _ => Err(USAGE.into()),
    }
}

/// Tells the station of this computer, when it runs, what changes from now on.
fn teller(store: &Store<Mailbox>) -> Result<Teller, String> {
    let mut teller = Teller::start(fathomdigital_rig::default_addr());
    teller.tell(&store.read()?);
    Ok(teller)
}

fn send(
    store: &Store<Mailbox>,
    number: u32,
    options: &Options,
    out: &mut dyn Write,
) -> Result<(), String> {
    let (Some(call), Some(tnc)) = (options.call.as_deref(), options.kiss) else {
        return Err(USAGE.into());
    };
    // Without a TNC the message stays queued.
    let mut stream = connect(tnc.addr)?;
    let mut teller = teller(store)?;
    let sent = mail::send(store, &mut stream, number, call, &options.path);
    teller.tell(&store.read()?);
    sent?;
    writeln!(out, "message {number} handed to the TNC at {}", tnc.addr).map_err(io_err)?;
    let wait = Duration::from_secs(options.wait.unwrap_or(30));
    watch(
        stream,
        store,
        call,
        Some(wait),
        Some(number),
        &mut teller,
        out,
    )?;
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
    store: &Store<Mailbox>,
    number: u32,
    options: &Options,
    out: &mut dyn Write,
) -> Result<(), String> {
    let tnc = options.kiss.ok_or(USAGE)?;
    // A message that wants none is refused before the TNC is opened.
    let known = store.read()?.acknowledgement(number, &[]);
    known.map_err(|e| e.to_string())?;
    mail::acknowledge(store, &mut connect(tnc.addr)?, number, &options.path)?;
    writeln!(out, "acknowledgement of {number} handed to the TNC").map_err(io_err)
}

/// Take in what the TNC hears until `limit`, or until `awaited` is answered.
fn watch(
    mut stream: TcpStream,
    store: &Store<Mailbox>,
    call: &str,
    limit: Option<Duration>,
    awaited: Option<u32>,
    teller: &mut Teller,
    out: &mut dyn Write,
) -> Result<(), String> {
    let started = Instant::now();
    let mut listener = Listener::default();
    while limit.is_none_or(|limit| started.elapsed() < limit) {
        let (changes, mailbox) = match listener.poll(&mut stream, store, call) {
            Ok(Some(news)) => news,
            Ok(None) => continue,
            Err(why) if why == CLOSED => return writeln!(out, "{why}").map_err(io_err),
            Err(why) => return Err(why),
        };
        teller.tell(&mailbox);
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
