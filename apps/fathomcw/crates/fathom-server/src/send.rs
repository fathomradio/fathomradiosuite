//! `fathom send`: CW from the keyboard and from other suite apps, through the
//! station owner. It starts unarmed and then transmits nothing.

use std::io::BufRead;
use std::net::SocketAddr;
use std::time::Duration;

use clap::Args;
use fathom_core::SendSpeed;
use fathomcw_keyer::{open_output, KeyOn, Keyer, KeyerConfig, Message, Requests, StationSource};

#[derive(Args)]
pub struct SendArgs {
    /// Allow transmitting from the start. Without it, messages are only shown
    /// until you type /arm.
    #[arg(long)]
    arm: bool,
    /// Sound output that feeds the radio. Without it, the system's default is
    /// used.
    #[arg(long, value_name = "DEVICE")]
    audio_out: Option<String>,
    /// Serial port whose control line closes the radio's key, with the radio
    /// in CW. No tone is played then. Nothing else may be on the port.
    #[arg(long, value_name = "PORT", conflicts_with = "audio_out")]
    key_port: Option<String>,
    /// The line of --key-port that closes the key: dtr or rts.
    #[arg(
        long,
        value_name = "LINE",
        default_value = "dtr",
        requires = "key_port"
    )]
    key_line: KeyOn,
    /// Speed of messages that do not bring their own.
    #[arg(long, default_value_t = 20.0)]
    wpm: f32,
    /// Overall speed. Lower than --wpm adds time between characters.
    #[arg(long)]
    effective: Option<f32>,
    /// Tone sent to the radio. On USB the signal is this far above the dial.
    #[arg(long, default_value_t = 600.0)]
    pitch_hz: f32,
    /// Level of the tone, above 0 to 1. Set it so the radio's ALC barely moves.
    #[arg(long, default_value_t = 0.5)]
    level: f32,
    /// Longest the transmitter may stay keyed. Longer messages are refused.
    #[arg(long, value_name = "SECONDS", default_value_t = 60)]
    max_tx_s: u64,
    /// Time from keying to the first element.
    #[arg(long, value_name = "MS", default_value_t = 100)]
    ptt_lead_ms: u64,
    /// Time from the last element to unkeying. Raise it if endings are cut.
    #[arg(long, value_name = "MS", default_value_t = 150)]
    ptt_tail_ms: u64,
    /// The station service on this computer.
    #[arg(long, value_name = "ADDR", default_value = "127.0.0.1:7311")]
    station: SocketAddr,
}

/// A line from the keyboard.
#[derive(Debug, PartialEq)]
enum Line {
    Text(String),
    Stop,
    Arm(bool),
    Wpm(f32),
    Quit,
    Unknown(String),
}

fn read_line(line: &str) -> Line {
    let line = line.trim();
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        // Enter alone stops, so nothing needs to be typed in a hurry.
        (None, ..) | (Some("/stop"), None, _) => Line::Stop,
        (Some("/arm"), None, _) => Line::Arm(true),
        (Some("/disarm"), None, _) => Line::Arm(false),
        (Some("/quit"), None, _) => Line::Quit,
        (Some("/wpm"), Some(wpm), None) => wpm
            .parse()
            .map_or_else(|_| Line::Unknown(line.into()), Line::Wpm),
        (Some(word), ..) if word.starts_with('/') => Line::Unknown(line.into()),
        _ => Line::Text(line.into()),
    }
}

/// Send until the input ends, then finish what is waiting.
pub fn run(args: &SendArgs) -> Result<(), String> {
    if args.max_tx_s == 0 || args.max_tx_s > 600 {
        return Err("--max-tx-s must be 1 to 600".into());
    }
    let config = KeyerConfig {
        speed: SendSpeed::farnsworth(args.wpm, args.effective.unwrap_or(args.wpm)),
        pitch_hz: args.pitch_hz,
        level: args.level,
        lead: Duration::from_millis(args.ptt_lead_ms),
        tail: Duration::from_millis(args.ptt_tail_ms),
        max_key: Duration::from_secs(args.max_tx_s),
    };
    if !args.station.ip().is_loopback() {
        return Err("the station must be on this computer".into());
    }
    // Ctrl-C, a kill or a crash unkeys before the process ends.
    fathom_rig::install_tx_release();
    let who = fathomcw_keyer::identity();
    let source = StationSource {
        at: args.station.into(),
        who: who.clone(),
    };
    let (device, port, on) = (args.audio_out.clone(), args.key_port.clone(), args.key_line);
    let keyer = Keyer::start(
        config,
        Box::new(source),
        move || open_output(port.as_deref(), on, device.as_deref()),
        |event| println!("{event}"),
    )?;
    println!("Type text and press Enter to send it. Enter alone stops at once.");
    println!("  /arm      Allow transmitting");
    println!("  /disarm   Stop transmitting");
    println!("  /wpm N    Set the speed in words per minute");
    println!("  /quit     Stop and end the program");
    if args.arm {
        keyer.arm(true);
    } else {
        println!(
            "Transmitting is not allowed yet. Messages are only shown. Type /arm to allow it."
        );
    }
    let requests = Requests::start(args.station.into(), who, &keyer, true, |said| {
        println!("station: {said}");
    })
    .map_err(|err| err.to_string())?;
    for line in std::io::stdin().lock().lines() {
        match read_line(&line.map_err(|err| err.to_string())?) {
            Line::Text(text) => keyer.send(Message {
                text,
                ..Message::default()
            }),
            Line::Stop => keyer.stop(),
            Line::Arm(on) => keyer.arm(on),
            Line::Wpm(wpm) => {
                if let Err(why) = keyer.set_speed(SendSpeed::standard(wpm)) {
                    println!("{why}");
                }
            }
            // Dropping the keyer stops at once.
            Line::Quit => return Ok(()),
            Line::Unknown(line) => println!("{line} is not a command. Nothing was sent."),
        }
    }
    keyer.finish();
    drop(requests);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{read_line, Line};

    #[test]
    fn an_empty_line_stops_and_a_mistyped_command_is_not_sent() {
        assert_eq!(read_line("  "), Line::Stop);
        assert_eq!(read_line("/stop"), Line::Stop);
        assert_eq!(
            read_line(" cq de n0call <ar> "),
            Line::Text("cq de n0call <ar>".into())
        );
        assert_eq!(read_line("/wpm 25"), Line::Wpm(25.0));
        assert_eq!(read_line("/arm"), Line::Arm(true));
        assert_eq!(read_line("/disarm"), Line::Arm(false));
        assert_eq!(read_line("/quit"), Line::Quit);
        for bad in ["/amr", "/wpm", "/wpm fast", "/arm now", "/stop it"] {
            assert_eq!(read_line(bad), Line::Unknown(bad.into()), "{bad}");
        }
    }
}
