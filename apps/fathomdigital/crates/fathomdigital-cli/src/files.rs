//! `fathomdigital files`: send and receive files over a running FathomModem.
//!
//! The modem owns the radio. `send`, `broadcast` and `resume` are the
//! commands that put a file on the air, each once for one operator command.
//! `listen` answers a station that sent a file, to say that it arrived whole.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use fathomdigital_files::{Direction, Entry, Files, State};
use fathomdigital_rig::ModemEndpoint;

use crate::keyboard::io_err;
use crate::store::data_dir;

pub const USAGE: &str = "\
usage: fathomdigital files list
       fathomdigital files listen [--seconds N]
       fathomdigital files send FILE --to CALL [--resumable]
       fathomdigital files broadcast FILE
       fathomdigital files resume NUMBER
       fathomdigital files save NUMBER FILE
       fathomdigital files delete NUMBER
       every files command takes [--modem 127.0.0.1:8303] [--dir FOLDER]
";

#[derive(Default)]
struct Options {
    words: Vec<String>,
    to: Option<String>,
    resumable: bool,
    seconds: Option<u64>,
    modem: Option<ModemEndpoint>,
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
        if arg == "--resumable" {
            options.resumable = true;
            continue;
        }
        let value = args.next().ok_or(USAGE)?;
        match arg.as_str() {
            "--to" => options.to = Some(value.clone()),
            "--seconds" => {
                let seconds = value.parse();
                options.seconds =
                    Some(seconds.map_err(|_| format!("{arg}: {value} is not a number"))?);
            }
            "--modem" => {
                options.modem = Some(ModemEndpoint::parse(value).map_err(|e| e.to_string())?);
            }
            "--dir" => options.dir = Some(value.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(options)
}

/// `files COMMAND`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let options = parse(args)?;
    let words: Vec<&str> = options.words.iter().map(String::as_str).collect();
    if words.is_empty() {
        return Err(USAGE.into());
    }
    let dir = options
        .dir
        .or_else(|| Some(data_dir()?.join("fathomdigital").join("files")))
        .ok_or("no home directory; name the folder with --dir")?;
    let mut files = Files::open(&dir)?;
    let modem = options.modem.unwrap_or_else(ModemEndpoint::loopback).api;
    let number = |text: &str| text.parse::<u32>().map_err(|_| USAGE.to_string());
    let read = |file: &str| std::fs::read(file).map_err(|e| format!("{file}: {e}"));
    let limit = options.seconds.map(Duration::from_secs);
    match words.as_slice() {
        ["list"] => {
            for entry in files.entries() {
                writeln!(out, "{}", line(entry)).map_err(io_err)?;
            }
            Ok(())
        }
        ["listen"] => {
            files.connect(modem)?;
            let call = files.call().unwrap_or_default().to_string();
            writeln!(out, "{call} is ready for files at {modem}").map_err(io_err)?;
            follow(&mut files, None, limit, out)
        }
        ["send", file] => {
            let to = options.to.as_deref().ok_or(USAGE)?;
            let data = read(file)?;
            files.connect(modem)?;
            let number = files.send(to, file, &data, options.resumable)?;
            follow(&mut files, Some(number), limit, out)
        }
        ["broadcast", file] => {
            let data = read(file)?;
            files.connect(modem)?;
            let number = files.broadcast(file, &data)?;
            follow(&mut files, Some(number), limit, out)
        }
        ["resume", n] => {
            files.connect(modem)?;
            files.resume(number(n)?)?;
            follow(&mut files, Some(number(n)?), limit, out)
        }
        ["save", n, file] => {
            files.save_as(number(n)?, file.as_ref())?;
            writeln!(out, "saved {file}").map_err(io_err)
        }
        ["delete", n] => {
            // The modem also forgets its part, when it is running.
            let _ = files.connect(modem);
            files.remove(number(n)?)
        }
        _ => Err(USAGE.into()),
    }
}

/// Print changes until transfer `only` ends, or until `limit`.
fn follow(
    files: &mut Files,
    only: Option<u32>,
    limit: Option<Duration>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let started = Instant::now();
    let mut shown: Vec<String> = files.entries().iter().map(line).collect();
    loop {
        if limit.is_some_and(|limit| started.elapsed() > limit) {
            return Ok(());
        }
        files.poll(Duration::from_millis(200))?;
        for entry in files.entries() {
            let text = line(entry);
            if !shown.contains(&text) {
                writeln!(out, "{text}").map_err(io_err)?;
                out.flush().map_err(io_err)?;
                shown.retain(|old| !old.starts_with(&format!("{}\t", entry.number)));
                shown.push(text);
            }
        }
        let Some(entry) = only.and_then(|n| files.entry(n)) else {
            continue;
        };
        match &entry.state {
            state if state.is_active() => {}
            State::Stopped { why, .. } => return Err(why.clone()),
            State::Damaged => return Err("the other station got a damaged file".into()),
            _ => {
                // The modem still says goodbye to the other station.
                let _ = files.poll(Duration::from_millis(200));
                return Ok(());
            }
        }
    }
}

fn line(entry: &Entry) -> String {
    let way = match entry.direction {
        Direction::Send => "to",
        Direction::Receive => "from",
    };
    let peer = if entry.peer == "*" {
        "all"
    } else {
        &entry.peer
    };
    let name = if entry.name.is_empty() {
        "?"
    } else {
        &entry.name
    };
    let size = entry.size.map_or("?".into(), |n| n.to_string());
    let state = match (&entry.state, entry.direction) {
        (State::Calling, _) => "waiting".into(),
        (State::Moving, _) => "under way".into(),
        (State::Checking, _) => "all sent, waiting for the check".into(),
        (State::Verified, _) => "whole and checked".into(),
        (State::Unchecked, Direction::Send) => "delivered, not checked as a whole".into(),
        (State::Unchecked, Direction::Receive) => "received, not checked".into(),
        (State::Damaged, _) => "damaged".into(),
        (State::Sent, _) => "sent, nobody confirms a broadcast".into(),
        (State::Stopped { why, can_resume }, _) => {
            let more = if *can_resume { "; can go on" } else { "" };
            format!("stopped: {why}{more}")
        }
    };
    let mut line = format!(
        "{}\t{way} {peer}\t{name}\t{} of {size} bytes\t{state}",
        entry.number, entry.done
    );
    if let Some(signature) = &entry.signature {
        line.push_str(&format!("\t{signature}"));
    }
    if let Some(to) = &entry.saved_to {
        line.push_str(&format!("\tsaved to {to}"));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read_and_a_modem_elsewhere_is_refused() {
        let run = |line: &str| {
            let args: Vec<String> = line.split(' ').map(String::from).collect();
            run(&args, &mut Vec::new()).unwrap_err()
        };
        let dir = std::env::temp_dir().join(format!("fathom-files-cli-{}", std::process::id()));
        let at = format!("--dir {}", dir.display());
        assert_eq!(run(&format!("send Cargo.toml {at}")), USAGE);
        assert!(run(&format!("listen --modem 192.0.2.1:8303 {at}")).contains("192.0.2.1"));
        assert!(run(&format!("save 1 x {at}")).contains("no such transfer"));
        assert_eq!(run(&format!("fly {at}")), USAGE);
        // Port 1 has no modem, so nothing is sent or listed.
        let sent = run(&format!(
            "send Cargo.toml --to K1ABC --modem 127.0.0.1:4 {at}"
        ));
        assert!(sent.contains("no modem"), "{sent}");
        assert!(Files::open(&dir).unwrap().entries().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
