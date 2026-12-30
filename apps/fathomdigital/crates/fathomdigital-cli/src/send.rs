//! `fathomdigital send`: one operator-started transmission.
//!
//! The station keys the radio when it is running. Without it, only a
//! `rigctld` the operator names does. The radio's frequency and mode are left
//! alone.

use std::io::Write;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use fathomdigital_rig::{install_tx_release, transmit_switch, Link, RigLink};
use fathomdigital_server::compose::{self, Order, Sending};
use fathomdigital_server::transmit::{transmit, Card, Outcome, Playback, Silent, Timing};
use fathomdigital_server::turn::Turn;

use crate::capture::{self, Capture};
use crate::form;
use crate::ft::{FtOptions, SlowOptions};
use crate::keyboard::{io_err, take_rsid, ModeOptions, MODE_USAGE};
use crate::macros::Fields;
use crate::packet::utc;

pub const USAGE: &str = "\
usage: fathomdigital send TEXT --output NAME|default|none [--station 127.0.0.1:7311]
       fathomdigital send --macro NAME [--with FIELD=VALUE]... --output NAME|default|none
       fathomdigital send --form FILE --output NAME|default|none
       [--save FILE] [--rigctld ADDR] [--max-tx-s 60] [--ptt-lead-ms 100] [--ptt-tail-ms 200] [MODE OPTIONS]
       With --rsid, a keyboard mode is named by its RSID before the message.
       With --mode ft8|ft4: [--turn next|even|odd]. One message is sent in one period.
";

/// Longest transmission that can be asked for.
const MAX_TX_S: u64 = 600;
/// How far the watchdog is set past the planned end.
const MARGIN: Duration = Duration::from_secs(2);

struct Options {
    text: String,
    output: String,
    station: SocketAddr,
    rigctld: Option<SocketAddr>,
    max_tx: Duration,
    timing: Timing,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let (fields, args) = Fields::take(args)?;
    let usage = || format!("{USAGE}{MODE_USAGE}");
    let (mut text, mut output, mut rigctld, mut saved) = (None, None, None, None);
    let mut form = None;
    let mut station = SocketAddr::from(([127, 0, 0, 1], fathom_ipc::DEFAULT_PORT));
    let (mut max_tx, mut timing) = (60, Timing::default());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            if text.replace(arg.clone()).is_some() {
                return Err(usage());
            }
            continue;
        }
        let value = args.next().ok_or_else(usage)?;
        let number = || {
            value
                .parse::<u64>()
                .map_err(|_| format!("{arg}: {value} is not a number"))
        };
        let addr = || {
            value
                .parse()
                .map_err(|_| format!("{arg}: {value} is not an address"))
        };
        match arg.as_str() {
            "--form" => form = Some(form::to_send(value)?),
            "--macro" => saved = Some(value.clone()),
            "--output" => output = Some(value.clone()),
            "--station" => station = addr()?,
            "--rigctld" => rigctld = Some(addr()?),
            "--max-tx-s" => max_tx = number()?,
            "--ptt-lead-ms" => timing.lead = Duration::from_millis(number()?.min(5_000)),
            "--ptt-tail-ms" => timing.tail = Duration::from_millis(number()?.min(5_000)),
            _ => return Err(usage()),
        }
    }
    if !(1..=MAX_TX_S).contains(&max_tx) {
        return Err(format!("--max-tx-s must be 1 to {MAX_TX_S}"));
    }
    let text = match saved {
        Some(name) if text.is_none() && form.is_none() => Some(fields.fill(&name)?),
        None if fields.is_empty() && (text.is_none() || form.is_none()) => text.or(form),
        _ => return Err(usage()),
    };
    Ok(Options {
        text: text
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(usage)?,
        output: output.ok_or_else(usage)?,
        station,
        rigctld,
        max_tx: Duration::from_secs(max_tx),
        timing,
    })
}

/// `send TEXT`.
pub fn send(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (file, rest) = capture::take(args)?;
    if let Some((ft, rest)) = FtOptions::take(&rest)? {
        let place = ft.base_hz + ft.mode.width_hz() / 2.0;
        return send_period(ft.mode.id(), place, &rest, file, out);
    }
    if let Some((slow, rest)) = SlowOptions::take(&rest)? {
        return match slow {
            SlowOptions::Wspr { center_hz } => send_period("wspr", center_hz, &rest, file, out),
            SlowOptions::Jt { mode, center_hz } => {
                send_period(mode.id, center_hz, &rest, file, out)
            }
        };
    }
    let (announced, rest) = take_rsid(&rest);
    let (mode, rest) = ModeOptions::take(&rest)?;
    let options = parse(&rest)?;

    // Everything that can fail without the radio comes first.
    let mut playback: Box<dyn Playback> = match options.output.as_str() {
        "none" => Box::new(Silent::default()),
        "default" => Box::new(Card::open(None)?),
        name => Box::new(Card::open(Some(name))?),
    };
    let capture = file.map(|file| Capture::open(&file, "tx")).transpose()?;
    let samples = mode.message(&options.text, announced, playback.rate())?;
    let keyed = options.timing.keyed(samples.len(), playback.rate());
    if keyed > options.max_tx {
        return Err(format!(
            "this takes {:.0} s to send, over the {} s of --max-tx-s",
            keyed.as_secs_f64().ceil(),
            options.max_tx.as_secs()
        ));
    }
    let switch = transmit_switch(options.station, options.rigctld, keyed + MARGIN)
        .map_err(|e| e.to_string())?;
    let mut rig = RigLink::new(Link::Standalone {
        reason: "only the transmitter is used".into(),
    });
    writeln!(
        out,
        "sending {:?}, {:.1} s, through {}",
        options.text,
        keyed.as_secs_f64(),
        switch.describe()
    )
    .map_err(io_err)?;
    rig.arm(switch);
    // From here Ctrl-C, a kill or a crash unkeys, and the loop sees it.
    install_tx_release();
    let running = AtomicBool::new(false);
    let outcome = transmit(
        &mut rig,
        playback.as_mut(),
        &samples,
        options.timing,
        &running,
    )?;
    end(outcome, &options.text, capture, out)
}

/// One message of a mode with periods, in the next that suits.
fn send_period(
    mode: &str,
    center_hz: f64,
    args: &[String],
    file: Option<String>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut rest = args.to_vec();
    let mut turn = Turn::default();
    if let Some(at) = rest.iter().position(|arg| arg == "--turn") {
        turn = rest
            .get(at + 1)
            .and_then(|name| Turn::named(name))
            .ok_or("--turn is next, even or odd")?;
        rest.drain(at..at + 2);
    }
    let options = parse(&rest)?;
    let order = Order {
        text: options.text.clone(),
        mode: mode.into(),
        center_hz: Some(center_hz),
        turn,
        clock_ms: 0,
        reverse: false,
        output: match options.output.as_str() {
            "none" => compose::Output::None,
            "default" => compose::Output::Default,
            name => compose::Output::Device { name: name.into() },
        },
        rigctld: options.rigctld,
        picture: None,
        announce: false,
        max_tx_s: options.max_tx.as_secs(),
    };
    let capture = file.map(|file| Capture::open(&file, "tx")).transpose()?;
    let running = AtomicBool::new(false);
    let mut said = Ok(());
    let outcome = compose::send(
        &order,
        options.station,
        options.timing,
        &running,
        &mut |news| {
            let line = match news {
                Sending::Waiting { text, starts_ms } => {
                    format!("{text:?} goes out at {}", utc(starts_ms))
                }
                Sending::Started {
                    seconds, through, ..
                } => format!("sending, {seconds:.1} s, through {through}"),
                Sending::Ended { .. } => return,
            };
            said = writeln!(out, "{line}").and_then(|()| out.flush());
        },
    )?;
    said.map_err(io_err)?;
    end(outcome, &options.text, capture, out)
}

/// Save what was sent, and say how it ended.
fn end(
    outcome: Outcome,
    text: &str,
    mut capture: Option<Capture>,
    out: &mut dyn Write,
) -> Result<(), String> {
    if let Some(capture) = &mut capture {
        let cut = if outcome == Outcome::Sent {
            ""
        } else {
            "[cut off] "
        };
        capture
            .add(&format!("{cut}{text}"))
            .and_then(|()| capture.finish())
            .map_err(|e| format!("the transmission is over, but not saved: {e}"))?;
    }
    match outcome {
        Outcome::Sent => writeln!(out, "sent").map_err(io_err),
        Outcome::Stopped => Err("stopped before the end".into()),
        Outcome::Station => Err("the station ended the transmission".into()),
        Outcome::Watchdog => Err("the watchdog ended the transmission".into()),
    }
}
