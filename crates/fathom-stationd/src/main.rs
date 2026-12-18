// SPDX-License-Identifier: MIT

//! `fathom-stationd` process. Passive receive, loopback only, managed rigctld off.

use std::env;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::time::Duration;

use fathom_ipc::wsjtx::DEFAULT_UDP_PORT;
use fathom_rig::{Backend, RigOptions, RigctldConfig};
use fathom_stationd::{start, Config};

fn main() -> ExitCode {
    match parse(env::args().skip(1)) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(config)) => match run(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("fathom-stationd: {err}");
                ExitCode::from(1)
            }
        },
        Err(err) => {
            eprintln!("fathom-stationd: {err}");
            ExitCode::from(2)
        }
    }
}

fn run(config: Config) -> std::io::Result<()> {
    let running = start(config)?;
    eprintln!(
        "fathom-stationd listening on {} ({})",
        running.addr(),
        running.radio_reason()
    );
    if let Some(addr) = running.wsjtx_addr() {
        eprintln!("WSJT-X UDP listening on {addr}");
    }
    running.serve_until_signal()
}

/// `Ok(None)` means help was printed.
fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Config>, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut config = Config::default();
    let mut manage = false;
    let mut model = None;
    let mut device = None;
    let mut rigctld = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--help" | "-h" => {
                print_help();
                return Ok(None);
            }
            "--listen" => config.listen = parse_addr(&value(&args, &mut index, "--listen")?)?,
            "--rigctld" => {
                rigctld = Some(parse_addr(&value(&args, &mut index, "--rigctld")?)?);
            }
            "--manage-rigctld" => manage = true,
            "--model" => {
                model = Some(
                    value(&args, &mut index, "--model")?
                        .parse::<u32>()
                        .map_err(|_| "model is not a number".to_string())?,
                );
            }
            "--device" => device = Some(value(&args, &mut index, "--device")?),
            "--arm-tx" => config.passive_rx = false,
            "--max-key-ms" => {
                let ms: u64 = value(&args, &mut index, "--max-key-ms")?
                    .parse()
                    .map_err(|_| "max-key-ms is not a number".to_string())?;
                if ms == 0 || ms > 3_600_000 {
                    return Err("max-key-ms must be between 1 and 3600000".into());
                }
                config.max_key = Duration::from_millis(ms);
                config.max_lease = config.max_key;
            }
            "--audio" => config.open_audio = true,
            "--wsjtx-udp" => {
                let next = args.get(index + 1).map(String::as_str);
                if next.is_some_and(|text| !text.starts_with('-') && text.contains(':')) {
                    index += 1;
                    config.wsjtx = Some(parse_addr(&args[index])?);
                } else {
                    config.wsjtx = Some(SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_UDP_PORT)));
                }
            }
            other => return Err(format!("unknown argument {other}")),
        }
        index += 1;
    }
    if manage && rigctld.is_some() {
        return Err("choose either --rigctld or --manage-rigctld".into());
    }
    if manage {
        config.manage_rigctld = true;
        config.rig = RigOptions {
            passive_rx: config.passive_rx,
            backend: Backend::ManagedRigctld(RigctldConfig {
                model: model.unwrap_or(1),
                device: device.unwrap_or_default(),
                ..RigctldConfig::default()
            }),
        };
    } else if let Some(addr) = rigctld {
        config.rig = RigOptions {
            passive_rx: config.passive_rx,
            backend: Backend::Rigctld { addr },
        };
    }
    Ok(Some(config))
}

fn value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn parse_addr(text: &str) -> Result<SocketAddr, String> {
    text.parse().map_err(|_| format!("{text} is not host:port"))
}

fn print_help() {
    println!(
        "\
fathom-stationd

One process owns CAT, PTT, and audio for the suite.
It listens on 127.0.0.1 only. Passive receive is the default:
PTT is not sent, and the rigctl t command is not sent.

  --listen ADDR        Loopback address. Default 127.0.0.1:7311
  --rigctld ADDR       Use a rigctld that is already running
  --manage-rigctld     Start rigctld. Off unless this flag is set
  --model N            Hamlib model when starting rigctld
  --device PATH        Radio device when starting rigctld
  --arm-tx             Allow PTT. Default is passive receive
  --max-key-ms N       PTT watchdog in milliseconds. Default 120000
  --audio              Open the default capture and playback devices
  --wsjtx-udp [ADDR]   Listen for WSJT-X UDP. Default 127.0.0.1:2237
                       Off unless this flag is set. Datagrams never key
  --help
"
    );
}
