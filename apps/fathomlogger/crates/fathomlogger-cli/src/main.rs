//! Small command line for the logbook engine.
//!
//! The desktop shell is specified in `docs/shared-ui-spec.md` and is not this binary.
//! `check-adif`, `cabrillo`, and `validate` exercise the same parsers the shell will call.

#![forbid(unsafe_code)]

mod catalog;
mod field;
mod help;
mod listen;
mod logbook;
mod telnet;
use std::env;
use std::process::ExitCode;

use help::USAGE;

use fathomlogger_adif::{write_cabrillo, CabrilloLog, LineShape};
use fathomlogger_core::{Band, Callsign, Mode, Qso, UtcDate, UtcTime};

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(text) => {
            if !text.is_empty() {
                println!("{text}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}

fn run(args: Vec<String>) -> Result<String, String> {
    let command = args.first().map_or("help", String::as_str).to_string();
    match command.as_str() {
        "--help" | "-h" => return help::help(None),
        "help" => return help::help(args.get(1).map(String::as_str)),
        "version" | "--version" | "-V" => return Ok(help::version()),
        _ => {}
    }
    if args[1..].iter().any(|a| a == "--help" || a == "-h") {
        return help::help(Some(&command));
    }
    start(&command, args[1..].to_vec()).map_err(|error| help::explain(&command, error))
}

fn start(command: &str, args: Vec<String>) -> Result<String, String> {
    match command {
        "telnet" => telnet::run(args),
        "field" => field::run(args),
        "path" => fathomlogger_db::default_logbook_path()
            .map(|p| p.display().to_string())
            .ok_or_else(|| "no config folder; set FATHOMLOGGER_DB".to_string()),
        "profile" => catalog::profile(args),
        "parks" => catalog::parks(args),
        "summits" => catalog::summits(args),
        "import" => logbook::import(args),
        "search" => logbook::search(args),
        "export" => logbook::export(args),
        "listen" => listen::listen(args),
        "review" => listen::review(args),
        "station" => Ok(
            match fathomlogger_ipc::station().map_err(|e| e.to_string())? {
                fathomlogger_ipc::StationLink::Live(_) => "connected".into(),
                fathomlogger_ipc::StationLink::Standalone { .. } => "standalone".into(),
            },
        ),
        "check-adif" => {
            let path = args.first().ok_or(USAGE)?;
            let text = fathomlogger_adif::read_text(path.as_ref())
                .map_err(|err| format!("{path}: {err}"))?;
            let file = fathomlogger_adif::parse(&text).map_err(|err| err.to_string())?;
            let qsos = file.qsos().map_err(|err| err.to_string())?;
            Ok(format!("records: {}", qsos.len()))
        }
        "cabrillo" => cabrillo(args),
        "from-cabrillo" => from_cabrillo(args),
        "validate" => validate(args),
        _ => Err(USAGE.into()),
    }
}

/// A Cabrillo log as ADIF on standard output.
fn from_cabrillo(args: Vec<String>) -> Result<String, String> {
    let mut path = None;
    let mut digital = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--digital" => digital = Some(args.next().ok_or(USAGE)?),
            _ if path.is_none() => path = Some(arg),
            _ => return Err(USAGE.into()),
        }
    }
    let path = path.ok_or(USAGE)?;
    let text =
        fathomlogger_adif::read_text(path.as_ref()).map_err(|err| format!("{path}: {err}"))?;
    let log = fathomlogger_adif::read_cabrillo(&text, digital.as_deref())?;
    Ok(fathomlogger_adif::write(
        &fathomlogger_adif::AdifFile::export(&log.qsos, env!("CARGO_PKG_VERSION"), &[]),
    ))
}

fn cabrillo(args: Vec<String>) -> Result<String, String> {
    let path = args
        .first()
        .filter(|arg| !arg.starts_with("--"))
        .cloned()
        .ok_or(USAGE)?;
    let flags = parse_flags(
        &args[1..],
        &[
            "--call",
            "--contest",
            "--operator",
            "--band",
            "--power",
            "--grid",
            "--score",
            "--operators",
        ],
    )?;
    let required = |name: &str| {
        flags
            .get(name)
            .copied()
            .ok_or_else(|| format!("missing {name}"))
    };
    let call = Callsign::parse(required("--call")?).map_err(|e| e.to_string())?;
    let contest = required("--contest")?;
    let category_operator = required("--operator")?;
    let category_band = required("--band")?;
    let category_power = required("--power")?;
    let grid = flags
        .get("--grid")
        .map(|v| fathomlogger_core::Grid::parse(v))
        .transpose()
        .map_err(|e| e.to_string())?;
    let claimed_score = flags
        .get("--score")
        .map(|v| v.parse::<i64>())
        .transpose()
        .map_err(|_| "invalid --score")?;
    let text =
        fathomlogger_adif::read_text(path.as_ref()).map_err(|err| format!("{path}: {err}"))?;
    let file = fathomlogger_adif::parse(&text).map_err(|err| err.to_string())?;
    let qsos = file.qsos().map_err(|err| err.to_string())?;
    let builtins = fathomlogger_core::builtin_contests();
    // Two contests can share an ADIF name, and the Cabrillo name tells them apart.
    let definition = builtins
        .iter()
        .find(|d| d.cabrillo_name().eq_ignore_ascii_case(contest))
        .or_else(|| builtins.iter().find(|d| d.id.eq_ignore_ascii_case(contest)));
    let qsos = definition.map_or_else(|| qsos.clone(), |d| d.for_cabrillo(&qsos));
    write_cabrillo(&CabrilloLog {
        callsign: call.as_str(),
        contest: definition.map_or(contest, |d| d.cabrillo_name()),
        category_operator,
        category_band,
        category_power,
        category_mode: fathomlogger_adif::category_mode(&qsos),
        claimed_score,
        operators: flags.get("--operators").copied(),
        grid: grid.as_ref().map(fathomlogger_core::Grid::as_str),
        name: None,
        created_by: concat!("FathomLogger ", env!("CARGO_PKG_VERSION")),
        more: &[],
        shape: definition.map_or_else(LineShape::default, LineShape::of),
        left_out: &[],
        qtcs: &[],
        qsos: &qsos,
    })
}

fn validate(args: Vec<String>) -> Result<String, String> {
    let flags = parse_flags(
        &args,
        &["--call", "--date", "--time", "--band", "--mode", "--freq"],
    )?;
    let call = flags.get("--call").copied().ok_or("missing --call")?;
    let date = flags.get("--date").copied().ok_or("missing --date")?;
    let time = flags.get("--time").copied().ok_or("missing --time")?;
    let mut qso = Qso::new(
        Callsign::parse(call).map_err(|err| err.to_string())?,
        UtcDate::parse_adif(date).map_err(|err| err.to_string())?,
        UtcTime::parse_adif(time).map_err(|err| err.to_string())?,
    );
    if let Some(band) = flags.get("--band").copied() {
        qso.band = Some(Band::parse(band).map_err(|err| err.to_string())?);
    }
    if let Some(mode) = flags.get("--mode").copied() {
        qso.mode = Some(Mode::parse(mode));
    }
    if let Some(freq) = flags.get("--freq").copied() {
        qso.freq_hz =
            Some(fathomlogger_core::parse_mhz_to_hz(freq).map_err(|err| err.to_string())?);
    }
    qso.validate().map_err(|err| err.to_string())?;
    Ok(format!("ok {}", qso.call))
}

fn parse_flags<'a>(
    args: &'a [String],
    allowed: &[&str],
) -> Result<std::collections::BTreeMap<&'a str, &'a str>, String> {
    let mut flags = std::collections::BTreeMap::new();
    let mut iter = args.iter();
    while let Some(name) = iter.next() {
        if !allowed.contains(&name.as_str()) {
            return Err(format!("unknown option {name}"));
        }
        let value = iter
            .next()
            .filter(|v| {
                !v.starts_with("--") && !v.trim().is_empty() && !v.chars().any(char::is_control)
            })
            .ok_or_else(|| format!("missing or invalid value for {name}"))?;
        if flags.insert(name.as_str(), value.as_str()).is_some() {
            return Err(format!("{name} was given twice"));
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::Mode;
    use fathomlogger_ipc::wsjtx::{decode, encode, WsjtxMessage};
    use std::fs;

    #[test]
    fn validate_accepts_a_cw_contact_and_rejects_the_wrong_band() {
        let ok = run(vec![
            "validate".into(),
            "--call".into(),
            "N0CALL".into(),
            "--date".into(),
            "20261217".into(),
            "--time".into(),
            "194400".into(),
            "--band".into(),
            "20M".into(),
            "--mode".into(),
            "CW".into(),
            "--freq".into(),
            "14.025".into(),
        ])
        .unwrap();
        assert_eq!(ok, "ok N0CALL");
        let err = run(vec![
            "validate".into(),
            "--call".into(),
            "N0CALL".into(),
            "--date".into(),
            "20261217".into(),
            "--time".into(),
            "1944".into(),
            "--band".into(),
            "40M".into(),
            "--freq".into(),
            "14.025".into(),
        ]);
        assert!(err.is_err());
    }

    #[test]
    fn rejects_bad_options() {
        for line in [
            "--call",
            "--call --band",
            "--unknown x",
            "--call x --call y",
        ] {
            let args = line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>();
            assert!(parse_flags(&args, &["--call"]).is_err());
        }
    }

    #[test]
    fn mixed_modes_use_all_contacts() {
        let file = fathomlogger_adif::parse(
            "<CALL:6>K1AMXT<QSO_DATE:8>20261217<TIME_ON:6>194400<MODE:2>CW<EOR>",
        )
        .unwrap();
        let mut qsos = file.qsos().unwrap();
        assert_eq!(fathomlogger_adif::category_mode(&qsos), "CW");
        qsos.push(qsos[0].clone());
        qsos[1].mode = Some(Mode::Ssb);
        assert_eq!(fathomlogger_adif::category_mode(&qsos), "MIXED");
    }

    #[test]
    fn check_adif_and_cabrillo_share_one_file() {
        let path =
            std::env::temp_dir().join(format!("fathomlogger-cli-{}.adi", std::process::id()));
        fs::write(
            &path,
            "<ADIF_VER:5>3.1.4<EOH>\
             <CALL:6>K1AMXT<QSO_DATE:8>20261217<TIME_ON:6>194400<BAND:3>20M<MODE:2>CW\
             <FREQ:8>14.02500<RST_SENT:3>599<RST_RCVD:3>599<STX:3>001<SRX:3>002<EOR>\n",
        )
        .unwrap();
        let summary = run(vec!["check-adif".into(), path.display().to_string()]).unwrap();
        assert_eq!(summary, "records: 1");
        let cabrillo = run(vec![
            "cabrillo".into(),
            path.display().to_string(),
            "--call".into(),
            "N0CALL".into(),
            "--contest".into(),
            "TEST".into(),
            "--operator".into(),
            "SINGLE-OP".into(),
            "--band".into(),
            "20M".into(),
            "--power".into(),
            "HIGH".into(),
        ])
        .unwrap();
        assert!(!cabrillo.contains("GRID-LOCATOR:"));
        assert!(!cabrillo.contains("CLAIMED-SCORE:"));
        assert!(cabrillo.contains("CATEGORY-POWER: HIGH"));
        assert!(cabrillo.contains("QSO: 14025 CW 2026-12-17 1944 N0CALL 599 001 K1AMXT 599 002"));

        // The Cabrillo log reads back as the same contact in ADIF.
        let log = path.with_extension("log");
        fs::write(&log, &cabrillo).unwrap();
        let adif = run(vec!["from-cabrillo".into(), log.display().to_string()]).unwrap();
        let back = fathomlogger_adif::parse(&adif).unwrap().qsos().unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(
            (
                back[0].call.as_str(),
                back[0].stx.as_deref(),
                back[0].srx.as_deref()
            ),
            ("K1AMXT", Some("001"), Some("002"))
        );
        let _ = fs::remove_file(log);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_wsjt_x_logged_adif_datagram_becomes_a_qso() {
        let adif =
            "<CALL:6>K1AMXT<QSO_DATE:8>20261217<TIME_ON:6>194500<MODE:3>FT8<FREQ:9>14.074000<EOR>";
        let bytes = encode(&WsjtxMessage::LoggedAdif {
            id: "WSJT-X".into(),
            adif: adif.into(),
        });
        let WsjtxMessage::LoggedAdif { adif, .. } = decode(&bytes).unwrap() else {
            panic!("logged adif");
        };
        let file = fathomlogger_adif::parse(&adif).unwrap();
        let qsos = file.qsos().unwrap();
        assert_eq!(qsos[0].call.as_str(), "K1AMXT");
        assert_eq!(qsos[0].mode, Some(Mode::Ft8));
        assert_eq!(qsos[0].freq_hz, Some(14_074_000));
    }
}
