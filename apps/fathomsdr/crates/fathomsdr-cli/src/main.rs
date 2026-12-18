use fathomsdr_core::{Capture, Channel};
use std::process::ExitCode;
const USAGE: &str =
    "Usage: fathomsdr plan CENTER_HZ SAMPLE_RATE GUARD_HZ CHANNEL_HZ:WIDTH_HZ [...]";

fn run(args: &[String]) -> Result<(), &'static str> {
    match args {
        [] => println!("{USAGE}"),
        [flag] if flag == "--help" || flag == "-h" => println!("{USAGE}"),
        [cmd, center, rate, guard, receivers @ ..] if cmd == "plan" => {
            let capture = Capture::new(
                center.parse().map_err(|_| "invalid center")?,
                rate.parse().map_err(|_| "invalid rate")?,
                guard.parse().map_err(|_| "invalid guard")?,
            )?;
            let channels = receivers
                .iter()
                .map(|arg| {
                    let (hz, width) = arg.split_once(':').ok_or(USAGE)?;
                    Ok::<_, &'static str>(Channel {
                        center_hz: hz.parse().map_err(|_| "invalid frequency")?,
                        width_hz: width.parse().map_err(|_| "invalid width")?,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            for (index, offset) in capture.plan(&channels)?.iter().enumerate() {
                println!("RX {} | offset {offset:+} Hz", index + 1);
            }
        }
        _ => return Err(USAGE),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
