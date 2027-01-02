//! `fathomdigital winlink`: Winlink messages in a local inbox and outbox.
//!
//! Writing, listing and showing connect to nothing. `connect` makes one
//! session with a gateway, over the internet or by radio, and `wait` answers
//! one station that calls. The internet is
//! refused until the operator turned it on.

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use fathomdigital_rig::{ModemEndpoint, TncEndpoint, TncKind};
use fathomdigital_winlink::book::{Book, Draft, Entry, State};
use fathomdigital_winlink::desk::{connect, said, wait, Plan, Way};
use fathomdigital_winlink::message::date;
use fathomdigital_winlink::session::Account;

use crate::help::USAGE;
use crate::keyboard::io_err;

/// Where TNC programs have their AGWPE interface.
const AGWPE: &str = "127.0.0.1:8000";

/// In place of a gateway, when a station is waited for.
const WAITS: &str = "";

static STOP: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Options {
    words: Vec<String>,
    draft: Draft,
    lat: Option<f64>,
    lon: Option<f64>,
    server: Option<String>,
    tnc: Option<SocketAddr>,
    modem: Option<SocketAddr>,
    port: u8,
    via: Vec<String>,
    also: Vec<String>,
    peer: bool,
    password: Option<PathBuf>,
    dir: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            options.words.push(arg.clone());
            continue;
        }
        if arg == "--peer" {
            options.peer = true;
            continue;
        }
        let value = args.next().ok_or(USAGE)?;
        let list = || value.split(',').map(|v| v.trim().to_string());
        let odd = || format!("{arg}: {value} is not a number");
        let degrees = || value.parse::<f64>().map_err(|_| odd());
        match arg.as_str() {
            "--call" => options.draft.call.clone_from(value),
            "--to" => options.draft.to.extend(list()),
            "--cc" => options.draft.cc.extend(list()),
            "--subject" => options.draft.subject.clone_from(value),
            "--attach" => options.draft.files.push(value.into()),
            "--lat" => options.lat = Some(degrees()?),
            "--lon" => options.lon = Some(degrees()?),
            "--server" => options.server = Some(value.clone()),
            "--tnc" => options.tnc = Some(agwpe(value)?),
            "--modem" => {
                let modem = ModemEndpoint::parse(value).map_err(|e| e.to_string())?;
                options.modem = Some(modem.api);
            }
            "--port" => options.port = value.parse().map_err(|_| odd())?,
            "--via" => options.via.extend(list()),
            "--also" => options.also.extend(list()),
            "--password-file" => options.password = Some(value.into()),
            "--dir" => options.dir = Some(value.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(options)
}

fn agwpe(text: &str) -> Result<SocketAddr, String> {
    let tnc = TncEndpoint::parse(TncKind::Agwpe, text, false);
    Ok(tnc.map_err(|e| e.to_string())?.addr)
}

/// `winlink COMMAND`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let mut options = parse(args)?;
    let dir = options.dir.clone();
    let dir = dir.or_else(|| Some(fathomdigital_core::data_dir()?.join("winlink")));
    let book = Book::open(&dir.ok_or("no home directory; name the folder with --dir")?)?;
    let words = std::mem::take(&mut options.words);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let number = |text: &str| text.parse::<u32>().map_err(|_| USAGE.to_string());
    let queued = |number: u32| format!("message {number} waits; nothing was sent");
    let says = match words.as_slice() {
        ["list"] => return list(&book, out),
        ["write", text] => {
            options.draft.body = (*text).into();
            queued(book.write(&options.draft)?)
        }
        ["position", rest @ ..] if rest.len() < 2 => {
            let (Some(lat), Some(lon)) = (options.lat, options.lon) else {
                return Err(USAGE.into());
            };
            let comment = rest.first().copied().unwrap_or_default();
            queued(book.position(&options.draft.call, lat, lon, comment)?)
        }
        ["show", n] => return show(&book, number(n)?, out),
        ["save", n, file, path] => {
            let index = number(file)?.checked_sub(1).ok_or(USAGE)?;
            book.save(number(n)?, index as usize, path.as_ref())?;
            format!("saved {path}")
        }
        ["again", n] => {
            book.again(number(n)?)?;
            queued(number(n)?)
        }
        ["remove", n] => {
            book.remove(number(n)?)?;
            format!("removed message {n}")
        }
        ["internet", word @ ("on" | "off")] => {
            book.allow_internet(*word == "on")?;
            format!("Winlink over the internet is {word}")
        }
        ["wait", way @ ("packet" | "modem")] => return call(&book, &[way, WAITS], &options, out),
        ["connect", _, WAITS] => return Err(USAGE.into()),
        ["connect", way @ ..] => return call(&book, way, &options, out),
        _ => return Err(USAGE.into()),
    };
    writeln!(out, "{says}").map_err(io_err)
}

/// Who logs in, and whose messages are fetched too. The first line of
/// `secrets` is the password of the one, and `CALL PASSWORD` after it those of
/// the others.
fn accounts(options: &Options, secrets: &str) -> (Account, Vec<Account>) {
    let mut lines = secrets.lines();
    let own = Account {
        call: options.draft.call.clone(),
        password: lines.next().map(Into::into),
    };
    let known: Vec<(&str, &str)> = lines.filter_map(|l| l.trim().split_once(' ')).collect();
    let password = |call: &str| {
        let of = known
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(call));
        of.map(|(_, password)| password.trim().to_string())
    };
    let also = options.also.iter().map(|call| Account {
        call: call.clone(),
        password: password(call),
    });
    (own, also.collect())
}

fn call(book: &Book, way: &[&str], options: &Options, out: &mut dyn Write) -> Result<(), String> {
    let default = |text: &str| text.parse().expect("a loopback address");
    let way = match way {
        ["internet"] => Way::Internet {
            server: options.server.clone(),
        },
        ["packet", to] => Way::Packet {
            tnc: options.tnc.unwrap_or_else(|| default(AGWPE)),
            port: options.port,
            to: (*to).into(),
            via: options.via.clone(),
        },
        ["modem", to] => Way::Modem {
            addr: options.modem.unwrap_or(ModemEndpoint::loopback().api),
            to: (*to).into(),
        },
        _ => return Err(USAGE.into()),
    };
    let secrets = match &options.password {
        None => String::new(),
        Some(path) => {
            let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            String::from_utf8(text).map_err(|_| format!("{}: not text", path.display()))?
        }
    };
    let waits = matches!(&way, Way::Packet { to, .. } | Way::Modem { to, .. } if to == WAITS);
    let (own, also) = accounts(options, &secrets);
    let mut said_last = String::new();
    let show = |what: &str, _: usize, _: usize| {
        if what != said_last && writeln!(out, "{what}").is_err() {
            // Nobody reads this any more.
            STOP.store(true, Ordering::SeqCst);
        }
        what.clone_into(&mut said_last);
    };
    let (summary, result) = if waits {
        wait(book, &way, &own.call, &STOP, show)
    } else {
        let peer = options.peer;
        let plan = Plan {
            way,
            own,
            also,
            peer,
        };
        connect(book, &plan, &STOP, show)
    };
    writeln!(out, "{}", said(summary)).map_err(io_err)?;
    result
}

fn state(entry: &Entry) -> &'static str {
    match entry.state {
        State::Delivered {
            station: Some(_), ..
        } => "at the station",
        State::Waiting => "waits to be sent",
        State::Delivered { .. } => "at the gateway",
        State::Refused { .. } => "refused by the gateway",
        State::Received { unread: true, .. } => "new",
        State::Received { .. } => "read",
    }
}

fn list(book: &Book, out: &mut dyn Write) -> Result<(), String> {
    let list = book.list()?;
    let word = if list.internet { "on" } else { "off" };
    writeln!(out, "internet {word}").map_err(io_err)?;
    for entry in &list.messages {
        let who = match entry.state {
            State::Received { .. } => format!("from {}", entry.from),
            _ => format!("to {}", entry.to.join(",")),
        };
        let files = match entry.files.len() {
            0 => String::new(),
            count => format!("\t{count} attached"),
        };
        let (number, subject, state) = (entry.number, &entry.subject, state(entry));
        writeln!(out, "{number}\t{who}\t{subject}\t{state}{files}").map_err(io_err)?;
    }
    Ok(())
}

fn show(book: &Book, number: u32, out: &mut dyn Write) -> Result<(), String> {
    let message = book.read(number)?;
    let mut lines = vec![format!("From: {}", message.from)];
    lines.push(format!("To: {}", message.to.join(", ")));
    if !message.cc.is_empty() {
        lines.push(format!("Cc: {}", message.cc.join(", ")));
    }
    if let Some(ms) = message.date_ms {
        lines.push(format!("Date: {} UTC", date(ms)));
    }
    lines.push(format!("Subject: {}", message.subject));
    for (at, file) in message.files.iter().enumerate() {
        let (at, name, size) = (at + 1, &file.name, file.data.len());
        lines.push(format!("File {at}: {name}, {size} bytes"));
    }
    // What came from outside must not steer the terminal.
    let plain = |text: &str| text.replace(|c: char| c.is_control(), " ");
    for line in lines {
        writeln!(out, "{}", plain(&line)).map_err(io_err)?;
    }
    writeln!(out).map_err(io_err)?;
    for line in message.body.lines() {
        writeln!(out, "{}", plain(line)).map_err(io_err)?;
    }
    book.seen(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_file_has_one_for_each_call() {
        let args = ["--call", "N0CALL", "--also", "OCANN, K1ABD"].map(String::from);
        let options = parse(&args).unwrap();
        let (own, also) = accounts(&options, "my own one\r\nocann an other\r\n");
        assert!(own.password.as_deref() == Some("my own one"));
        assert!(also[0].call == "OCANN" && also[0].password.as_deref() == Some("an other"));
        assert!(also[1].call == "K1ABD" && also[1].password.is_none());
        assert!(accounts(&options, "").0.password.is_none());
    }
}
