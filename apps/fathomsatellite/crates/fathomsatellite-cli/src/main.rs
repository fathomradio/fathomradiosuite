use fathomsatellite_core::{downlink_hz, Pass};
use std::process::ExitCode;

const USAGE: &str =
    "Usage: fathomsatellite preview AOS_UNIX LOS_UNIX NOW_UNIX DOWNLINK_HZ RANGE_RATE_MPS";

fn run(args: &[String]) -> Result<(), &'static str> {
    match args {
        [] => println!("{USAGE}"),
        [flag] if flag == "--help" || flag == "-h" => println!("{USAGE}"),
        [cmd, aos, los, now, hz, rate] if cmd == "preview" => {
            let pass = Pass::new(
                aos.parse().map_err(|_| "invalid acquisition time")?,
                los.parse().map_err(|_| "invalid loss time")?,
            )?;
            let phase = pass.phase(now.parse().map_err(|_| "invalid observation time")?);
            let received = downlink_hz(
                hz.parse().map_err(|_| "invalid carrier")?,
                rate.parse().map_err(|_| "invalid range rate")?,
            )?;
            println!("Offline preview | {phase:?} | downlink {received} Hz");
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
