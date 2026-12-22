//! `fathom devices`: the operator's side of pairing, on the listener's own
//! computer.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Args, Subcommand};
use qrcode::render::unicode::Dense1x2;
use qrcode::QrCode;
use serde::Deserialize;

use super::control::{order, Command};
use super::desk::DeviceView;
use crate::config;

#[derive(Args)]
pub struct DevicesArgs {
    /// TOML file of the listener. When omitted, `/etc/fathom.toml` is used if
    /// it exists.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Folder of the listener's devices, when it was given with --pair-dir.
    #[arg(long, value_name = "DIR", global = true)]
    dir: Option<PathBuf>,
    #[command(subcommand)]
    what: What,
}

#[derive(Subcommand)]
enum What {
    /// Show the address, the fingerprint and the devices.
    List,
    /// Show a one-time code, then ask about the device that uses it.
    Add,
    /// Let a device send CW with your transmitter.
    AllowSend { device: String },
    /// Take that back. Sending from it stops at once.
    NoSend { device: String },
    /// Take a device out. Its connections close at once.
    Remove { device: String },
    /// Stop what a page is sending and disarm it.
    Stop,
    /// Accept devices again after the address went away.
    Open,
}

#[derive(Deserialize)]
struct View {
    listen: std::net::SocketAddr,
    problem: Option<String>,
    fingerprint: Option<String>,
    code: Option<Code>,
    waiting: Vec<Waiting>,
    devices: Vec<DeviceView>,
    armed: Option<String>,
    fault: Option<String>,
}

#[derive(Deserialize)]
struct Code {
    text: String,
}

#[derive(Deserialize)]
struct Waiting {
    id: String,
    name: String,
    from: String,
}

fn ask(dir: &Path, command: Command) -> Result<View, String> {
    serde_json::from_value(order(dir, command)?).map_err(|err| err.to_string())
}

/// The device meant by an id or a name.
fn find<'a>(devices: &'a [DeviceView], wanted: &str) -> Result<&'a DeviceView, String> {
    if let Some(device) = devices.iter().find(|d| d.id == wanted) {
        return Ok(device);
    }
    let mut named = devices
        .iter()
        .filter(|d| d.name.to_lowercase() == wanted.to_lowercase());
    match (named.next(), named.next()) {
        (Some(device), None) => Ok(device),
        (Some(_), Some(_)) => Err(format!(
            "more than one device is called {wanted}: use the id"
        )),
        _ => Err(format!("there is no device {wanted}")),
    }
}

/// Run one command against the listener on this computer.
///
/// # Errors
///
/// The listener does not answer, or refuses the command.
pub fn run(args: DevicesArgs) -> Result<(), String> {
    let dir = match args.dir {
        Some(dir) => dir,
        None => config::load_config(args.config)?
            .0
            .pair_dir
            .map(PathBuf::from)
            .or_else(super::default_dir)
            .ok_or("this user has no data folder; name one with --dir")?,
    };
    let view = ask(&dir, Command::View)?;
    let send = |device: &str, on| -> Result<(), String> {
        let device = find(&view.devices, device)?;
        ask(
            &dir,
            Command::Send {
                id: device.id.clone(),
                on,
            },
        )?;
        let may = if on { "may" } else { "may not" };
        println!("{} {may} send CW", device.name);
        Ok(())
    };
    match args.what {
        What::List => list(&view),
        What::Add => add(&dir, &view)?,
        What::AllowSend { device } => send(&device, true)?,
        What::NoSend { device } => send(&device, false)?,
        What::Remove { device } => {
            let device = find(&view.devices, &device)?;
            let id = device.id.clone();
            ask(&dir, Command::Remove { id })?;
            println!("{} is removed", device.name);
        }
        What::Stop => {
            ask(&dir, Command::Stop)?;
            println!("stopped, and no page is armed");
        }
        What::Open => {
            ask(&dir, Command::Open)?;
            println!("opening https://{}", view.listen);
        }
    }
    Ok(())
}

fn list(view: &View) {
    println!("address      https://{}", view.listen);
    if let Some(problem) = &view.problem {
        println!("closed       {problem}");
    }
    println!(
        "fingerprint  {}",
        view.fingerprint.as_deref().unwrap_or("-")
    );
    if let Some(name) = &view.armed {
        println!("armed        {name}");
    }
    if let Some(fault) = &view.fault {
        println!("problem      {fault}");
    }
    if view.devices.is_empty() {
        println!("no devices; `fathom devices add` lets one in");
    }
    for device in &view.devices {
        println!(
            "{}  {:<10} {}  (last seen {})",
            device.id,
            if device.may_send {
                "may send"
            } else {
                "looks only"
            },
            device.name,
            device.seen.as_deref().unwrap_or("never")
        );
    }
}

/// Yes only when it was typed.
fn yes(question: &str) -> Result<bool, String> {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|err| err.to_string())?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn add(dir: &Path, view: &View) -> Result<(), String> {
    if let Some(problem) = &view.problem {
        return Err(format!("devices cannot connect now: {problem}"));
    }
    // One that sent its code while nobody was here to answer.
    if let Some(asked) = view.waiting.first() {
        return answer(dir, asked);
    }
    let view = ask(dir, Command::Code { on: true })?;
    let code = view.code.ok_or("no code was opened")?.text;
    let print = view.fingerprint.unwrap_or_default();
    let link = format!(
        "https://{}/join#code={code}&sha256={}",
        view.listen,
        print.replace(' ', "")
    );
    if let Ok(qr) = QrCode::new(&link) {
        println!("{}", qr.render::<Dense1x2>().build());
    }
    println!("On the device, open  https://{}/join", view.listen);
    println!("Code                 {code}  (works once, for ten minutes)");
    println!("Fingerprint          {print}");
    println!("The browser warns about the certificate. Its SHA-256 must be this fingerprint.");
    println!("Waiting for the device. Ctrl+C ends the waiting, and the code still works.");
    let asked = loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut view = ask(dir, Command::View)?;
        if let Some(asked) = view.waiting.pop() {
            break asked;
        }
        if view.code.is_none() {
            return Err("the code no longer works; run this again for a new one".into());
        }
    };
    answer(dir, &asked)
}

fn answer(dir: &Path, asked: &Waiting) -> Result<(), String> {
    let Waiting { id, name, from } = asked;
    let accept = yes(&format!(
        "{name} ({from}) asks to join. Is this your device, and did the fingerprint match?"
    ))?;
    let command = Command::Decide {
        id: id.clone(),
        accept,
    };
    ask(dir, command)?;
    if !accept {
        println!("{name} was refused");
        return Ok(());
    }
    println!("{name} is in and can look.");
    if yes("Let it send CW with your transmitter?")? {
        let id = id.clone();
        ask(dir, Command::Send { id, on: true })?;
        println!("{name} may send CW. Sending must still be armed on its page each time.");
    } else {
        println!("It cannot send. `fathom devices allow-send` changes that.");
    }
    Ok(())
}
