// SPDX-License-Identifier: GPL-2.0-or-later

//! `fathom-stationd` process. Passive receive, loopback only, managed rigctld off.

use std::env;
use std::io::IsTerminal;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::time::Duration;

use fathom_ipc::wsjtx::DEFAULT_UDP_PORT;
use fathom_ipc::RadioState;
use fathom_ipc::RotatorLimits;
use fathom_pairing::nearby::{find, Service};
use fathom_rig::native::{Model, Options, Port, PROFILES};
use fathom_rig::{Backend, RigOptions, RigctldConfig};
use fathom_stationd::connect::Restart;
use fathom_stationd::correct;
use fathom_stationd::extras::sockets;
use fathom_stationd::interlock::{End, Input, InterlockConfig, Wire};
use fathom_stationd::radios::{change_radio, is_name, list_radios, RadiosChange};
use fathom_stationd::{
    setups, start, ClockConfig, Config, ForwardTo, RadiosConfig, RotatorConfig, RotatorLink,
    Running, DEFAULT_PANEL_PORT,
};

/// Tell the terminal. Whoever started the station may have stopped reading,
/// which is no reason to stop: `eprintln!` would panic.
macro_rules! say {
    ($($text:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($text)*);
    }};
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1).peekable();
    if args.next_if(|a| a == "gateway-link").is_some() {
        return gateway_link(args.collect());
    }
    if args.next_if(|a| a == "nearby").is_some() {
        return nearby(args.collect());
    }
    if args.next_if(|a| a == "step-clock").is_some() {
        return step_clock(&args.collect::<Vec<_>>());
    }
    if args.next_if(|a| a == "setup").is_some() {
        return setup(args.collect());
    }
    if args.next_if(|a| a == "radios").is_some() {
        return radios(args.collect());
    }
    let action = if args.next_if(|a| a == "check-native").is_some() {
        check_native
    } else {
        run
    };
    let args: Vec<String> = args.collect();
    let config = build(args);
    match config {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(config)) => match action(config) {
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

/// What the options say, with what this user keeps. `Ok(None)` means help was
/// printed.
fn build(args: Vec<String>) -> Result<Option<Config>, String> {
    let file = setups_file(&args);
    let options = expand(args)?;
    parse(options.clone()).and_then(|config| {
        Ok(match config {
            Some(config) => Some(Config {
                restart: Some(Restart {
                    options,
                    check: |options| match parse(options.to_vec())? {
                        Some(config) => Ok(config),
                        None => Err("these options do not start a station".into()),
                    },
                    problem: None,
                }),
                identity: beside(&file, "station.json"),
                memories: beside(&file, "memories.json"),
                rules: file.as_ref().ok().and_then(Option::as_ref).map(|file| {
                    let radio = config.radios.as_ref().map_or("", |r| r.name.as_str());
                    fathom_stationd::rules::file_beside(file, radio)
                }),
                streams: fathom_stream::streams_dir(),
                recordings: fathom_recordings::library_dir(),
                setups: file?,
                ..config
            }),
            None => None,
        })
    })
}

/// Move this computer's clock. The panel runs it through the system's password
/// prompt.
fn step_clock(args: &[String]) -> ExitCode {
    let [ms] = args else {
        eprintln!("Usage: fathom-stationd step-clock MS\nMoves this computer's clock by MS milliseconds. Needs administrator rights.");
        return ExitCode::from(2);
    };
    let done = ms
        .parse()
        .map_err(|_| "milliseconds are a whole number".to_string())
        .and_then(correct::step);
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fathom-stationd: {err}");
            ExitCode::from(1)
        }
    }
}

/// List the gateways that answer on the network of one of this computer's
/// addresses.
fn nearby(args: Vec<String>) -> ExitCode {
    let own = match args.as_slice() {
        [own] => own.parse::<std::net::IpAddr>().ok(),
        _ => None,
    };
    let Some(own) = own else {
        eprintln!("Usage: fathom-stationd nearby ADDRESS\nADDRESS is this computer's address on the network, such as 192.168.1.30");
        return ExitCode::from(2);
    };
    match find(Service::Station, own, Duration::from_secs(3)) {
        Ok(found) if found.is_empty() => {
            println!("No station answered. It must run with --gateway-announce");
            ExitCode::from(1)
        }
        Ok(found) => {
            for addr in found {
                println!("https://{addr}/");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("fathom-stationd: {err}");
            ExitCode::from(1)
        }
    }
}

/// The operator's callsign and frequencies are beside the setups.
fn beside(
    setups: &Result<Option<std::path::PathBuf>, String>,
    name: &str,
) -> Option<std::path::PathBuf> {
    let file = setups.as_ref().ok()?.as_ref()?;
    Some(file.with_file_name(name))
}

/// Where setups are kept: the file named, or the user's own.
fn setups_file(args: &[String]) -> Result<Option<std::path::PathBuf>, String> {
    match args.iter().position(|a| a == "--setups") {
        Some(mut at) => Ok(Some(value(args, &mut at, "--setups")?.into())),
        None => Ok(setups::default_file()),
    }
}

/// Put a saved setup's options where `--setup NAME` is. What follows wins.
fn expand(args: Vec<String>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    // The file can be named before or after the setup.
    let file = setups_file(&args)?;
    let mut found = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--setups" => index += 1,
            "--setup" => {
                let name = value(&args, &mut index, "--setup")?;
                if std::mem::replace(&mut found, true) {
                    return Err("choose one --setup".into());
                }
                let file = file.as_deref().ok_or("this user has no data folder")?;
                out.extend(["--name".into(), name.trim().to_string()]);
                out.extend(setups::options(file, &name)?);
            }
            other => out.push(other.into()),
        }
        index += 1;
    }
    Ok(out)
}

/// `fathom-stationd setup list|save|remove`.
fn setup(mut args: Vec<String>) -> ExitCode {
    const USAGE: &str = "Usage: fathom-stationd setup list
       fathom-stationd setup save NAME OPTIONS
       fathom-stationd setup remove NAME
Add --setups FILE after setup to keep them in another file.";
    let mut file = setups::default_file();
    if args.first().is_some_and(|a| a == "--setups") && args.len() > 1 {
        file = Some(args.remove(1).into());
        args.remove(0);
    }
    let Some(file) = file else {
        eprintln!("fathom-stationd: this user has no data folder");
        return ExitCode::from(1);
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["list"] => setups::list(&file).map(|text| print!("{text}")),
        ["remove", name] => setups::remove(&file, name),
        ["save", name, options @ ..] => {
            let options: Vec<String> = options.iter().map(ToString::to_string).collect();
            setups::save(&file, name, &options, |options| {
                match parse(options.to_vec())? {
                    Some(_) => Ok(()),
                    None => Err("a setup holds only options that start the station".into()),
                }
            })
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fathom-stationd: {err}");
            ExitCode::from(1)
        }
    }
}

/// `fathom-stationd radios list|clear|forget`.
fn radios(mut args: Vec<String>) -> ExitCode {
    let mut dir = RadiosConfig::default_dir();
    if args.first().is_some_and(|a| a == "--radios-dir") && args.len() > 1 {
        dir = Some(args.remove(1).into());
        args.remove(0);
    }
    let Some(dir) = dir else {
        eprintln!("fathom-stationd: this user has no data folder");
        return ExitCode::from(1);
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["list"] => list_radios(&dir)
            .map(|all| {
                for radio in all {
                    let state = match radio.state {
                        RadioState::Off => "not running",
                        RadioState::Quiet => "radio does not answer",
                        RadioState::Receives => "receives",
                        RadioState::Transmits => "transmits",
                        RadioState::Unsure => "may still transmit",
                        RadioState::Other => "unknown",
                    };
                    let at = radio.station.map(|at| at.to_string()).unwrap_or_default();
                    println!(
                        "{}\t{state}\t{}\t{}\t{at}",
                        radio.name, radio.freq_hz, radio.mode
                    );
                }
            })
            .map_err(|e| format!("{}: {e}", dir.display())),
        ["clear", name] => change_radio(&dir, name, RadiosChange::Clear),
        ["forget", name] => change_radio(&dir, name, RadiosChange::Forget),
        _ => {
            eprintln!(
                "Usage: fathom-stationd radios list
       fathom-stationd radios clear NAME    you looked: it does not transmit
       fathom-stationd radios forget NAME
Add --radios-dir DIR after radios when they are kept in another folder."
            );
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fathom-stationd: {err}");
            ExitCode::from(1)
        }
    }
}

/// Print the link that opens the gateway's controls.
fn gateway_link(args: Vec<String>) -> ExitCode {
    let dir = match args.as_slice() {
        [] => fathom_gateway::default_dir(),
        [flag, dir] if flag == "--gateway-dir" => Some(dir.into()),
        _ => {
            eprintln!("Usage: fathom-stationd gateway-link [--gateway-dir DIR]");
            return ExitCode::from(2);
        }
    };
    let link = dir
        .ok_or_else(|| "this user has no data folder".to_string())
        .and_then(|dir| {
            fathom_gateway::controls_link(&dir).map_err(|e| format!("{}: {e}", dir.display()))
        });
    match link {
        Ok(link) => {
            println!("{link}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("fathom-stationd: no gateway link: {err}");
            ExitCode::from(1)
        }
    }
}

/// The radio's network user and password, on the first two lines of a file.
/// They are not options, because other programs can see those.
fn radio_login(addr: SocketAddr, file: &str) -> Result<fathom_rig::icomnet::Login, String> {
    let text = std::fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
    let mut lines = text.lines();
    let mut line = || lines.next().unwrap_or_default().to_string();
    Ok(fathom_rig::icomnet::Login {
        addr,
        user: line(),
        password: line(),
    })
}

/// One passive exchange, no station server, no shadow dial on failure.
fn check_native(config: Config) -> std::io::Result<()> {
    let Some(opts) = config.native else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "check-native requires --native and an explicit port",
        ));
    };
    let start = std::time::Instant::now();
    let mut radio = opts
        .connect()
        .map_err(|e| std::io::Error::new(e.kind(), format!("opening CAT port: {e}")))?;
    let hz = radio
        .frequency_hz()
        .map_err(|e| std::io::Error::new(e.kind(), format!("reading frequency: {e}")))?;
    let mode = radio
        .mode()
        .map_err(|e| std::io::Error::new(e.kind(), format!("reading mode: {e}")))?;
    println!(
        "{}  {hz} Hz  {mode}  passive  {} ms",
        opts.model.profile().id,
        start.elapsed().as_millis()
    );
    if config.scope {
        check_scope(&mut radio)
            .map_err(|e| std::io::Error::new(e.kind(), format!("reading the band scope: {e}")))?;
    }
    Ok(())
}

/// Read one line of the band scope and leave the scope as it was.
fn check_scope(radio: &mut fathom_rig::native::Session) -> std::io::Result<()> {
    radio.start_scope()?;
    let until = std::time::Instant::now() + Duration::from_secs(5);
    let mut line = Ok(None);
    while matches!(line, Ok(None)) && std::time::Instant::now() < until {
        line = radio.read_scope(std::time::Instant::now() + Duration::from_millis(100));
    }
    let stopped = radio.stop_scope();
    let line = line?.ok_or(std::io::ErrorKind::TimedOut)?;
    stopped?;
    println!(
        "band scope  {} to {} Hz  {} points",
        line.low_hz,
        line.high_hz,
        line.levels.len()
    );
    Ok(())
}

/// Run the station, and again with each radio that the operator chooses on its
/// panel. When one of those cannot start, the station goes on as it was.
fn run(mut config: Config) -> std::io::Result<()> {
    let mut running = start(config.clone())?;
    loop {
        announce(&running);
        let Some(name) = running.serve()? else {
            return Ok(());
        };
        let setups = config.setups.clone().unwrap_or_default();
        let args = vec![
            "--setups".into(),
            setups.to_string_lossy().into_owned(),
            "--setup".into(),
            name.clone(),
        ];
        // The ports and the radio are free only after this.
        drop(running);
        let next = build(args)
            .and_then(|next| next.ok_or_else(|| "it starts no station".into()))
            .and_then(|next| {
                let station = start(next.clone()).map_err(|e| e.to_string())?;
                Ok((next, station))
            });
        running = match next {
            Ok((next, station)) => {
                say!("Started again with the setup {name}, receive only");
                config = next;
                station
            }
            Err(why) => {
                say!("The setup {name} did not start: {why}");
                if let Some(restart) = &mut config.restart {
                    restart.problem = Some(format!("{name} did not start: {why}"));
                }
                start(config.clone())?
            }
        };
    }
}

fn announce(running: &Running) {
    say!(
        "fathom-stationd listening on {} ({})",
        running.addr(),
        running.radio_reason()
    );
    if let Some(addr) = running.wsjtx_addr() {
        say!("WSJT-X UDP listening on {addr}");
    }
    if let Some(addr) = running.panel_addr() {
        say!("Station panel at http://{addr}/");
    }
    match running.gateway() {
        None => {}
        Some(Err(err)) => say!("The gateway did not start: {err}"),
        Some(Ok(gateway)) => {
            match gateway.listening() {
                Ok(addr) => say!("Gateway for paired devices at https://{addr}/"),
                Err(why) => say!("The gateway is closed: {why}"),
            }
            if let Some(why) = gateway.hidden() {
                say!("Other computers cannot find the gateway by themselves: {why}");
            }
            // The link lets its reader accept devices, so it goes to a person
            // at a terminal and not into a log.
            if std::io::stderr().is_terminal() {
                say!("Add devices at {}", gateway.link());
            } else {
                say!("Run fathom-stationd gateway-link to add devices");
            }
        }
    }
}

/// `Ok(None)` means help was printed.
fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Config>, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut config = Config::default();
    let mut native = None;
    let mut gps_grid = false;
    let mut gps_delay = None;
    let mut bridge = None;
    let mut network: Option<SocketAddr> = None;
    let mut network_login = None;
    let mut baud = None;
    let mut civ_address = None;
    let mut line = None;
    let mut key_by = None;
    let mut hamlib_set = None;
    let mut manage = false;
    let mut model = None;
    let mut device = None;
    let mut rigctld = None;
    let mut cat = None;
    let mut rotator = None;
    let mut rotator_limits = None;
    let mut gateway = None;
    let mut gateway_dir = None;
    let mut gateway_announce = false;
    let mut gateway_receive = None;
    let mut gateway_controls = None;
    let mut radio = None;
    let mut radios_dir = None;
    let mut shares = Vec::new();
    let mut together = false;
    let mut follow = None;
    let mut rigctld_port = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--help" | "-h" => {
                print_help();
                return Ok(None);
            }
            "--version" | "-V" => {
                println!("fathom-stationd {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--list-native" => {
                for profile in PROFILES {
                    let modes = profile
                        .modes
                        .iter()
                        .map(|(name, _)| *name)
                        .collect::<Vec<_>>()
                        .join(" ");
                    println!(
                        "{}  experimental RX  VFO B {}  {modes}",
                        profile.id, profile.second_dial
                    );
                }
                return Ok(None);
            }
            "--scope" => config.scope = true,
            "--native" => native = Some(value(&args, &mut index, arg)?.parse::<Model>()?),
            "--cat-bridge" => bridge = Some(parse_addr(&value(&args, &mut index, arg)?)?),
            "--network" => {
                let text = value(&args, &mut index, arg)?;
                let port = fathom_rig::icomnet::CONTROL_PORT;
                let addr = text
                    .parse()
                    .or_else(|_| text.parse().map(|ip| SocketAddr::new(ip, port)));
                network = Some(addr.map_err(|_| "--network is an address such as 192.168.1.20")?);
            }
            "--network-login" => network_login = Some(value(&args, &mut index, arg)?),
            "--baud" => {
                baud = Some(
                    value(&args, &mut index, arg)?
                        .parse::<u32>()
                        .map_err(|_| "bad baud rate")?,
                )
            }
            "--civ-address" => {
                civ_address = Some(
                    u8::from_str_radix(value(&args, &mut index, arg)?.trim_start_matches("0x"), 16)
                        .map_err(|_| "bad CI-V address")?,
                )
            }
            "--line" => line = Some(line_settings(&value(&args, &mut index, arg)?)?),
            "--hamlib-set" => {
                hamlib_set = Some(hamlib_settings(&value(&args, &mut index, arg)?)?);
            }
            "--key-by" => key_by = Some(key_by_line(&value(&args, &mut index, arg)?)?),
            "--data-mode" => config.data_mode = value(&args, &mut index, arg)?.parse()?,
            "--listen" => config.listen = parse_addr(&value(&args, &mut index, "--listen")?)?,
            "--rigctld" => {
                rigctld = Some(parse_addr(&value(&args, &mut index, "--rigctld")?)?);
            }
            "--rigctld-password-file" => {
                config.rigctld_password = Some(value(&args, &mut index, arg)?.into());
            }
            "--cat" => cat = Some(fathom_rig::parse_link(&value(&args, &mut index, arg)?)?),
            "--gps" => {
                let text = value(&args, &mut index, arg)?;
                let (device, baud) = match text.rsplit_once(',') {
                    Some((device, baud)) => (
                        device.to_string(),
                        baud.parse::<u32>()
                            .ok()
                            .filter(|baud| *baud > 0)
                            .ok_or("bad GPS baud rate")?,
                    ),
                    None => (text, 9600),
                };
                if device.trim().is_empty() {
                    return Err("--gps needs a serial device".into());
                }
                set_clock(
                    &mut config,
                    ClockConfig::Gps {
                        device,
                        baud,
                        delay_ms: None,
                        grid: false,
                    },
                )?;
            }
            "--clock-audio" => {
                let name = value(&args, &mut index, arg)?;
                let audio = Some(name).filter(|name| name != "default");
                set_clock(&mut config, ClockConfig::Broadcast { audio })?;
            }
            "--gps-grid" => gps_grid = true,
            "--gps-delay-ms" => {
                gps_delay = Some(
                    value(&args, &mut index, arg)?
                        .parse::<u16>()
                        .ok()
                        .filter(|ms| *ms <= 2_000)
                        .ok_or("the GPS delay is 0 to 2000 milliseconds")?,
                );
            }
            "--clock-offset-ms" => {
                let offset_ms = value(&args, &mut index, arg)?
                    .parse::<i64>()
                    .ok()
                    .filter(|ms| ms.abs() <= 86_400_000)
                    .ok_or("clock offset must be milliseconds within one day")?;
                set_clock(&mut config, ClockConfig::Manual { offset_ms })?;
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
            "--panel" => {
                config.panel = Some(address_or(&args, &mut index, DEFAULT_PANEL_PORT)?);
            }
            "--rotctld" | "--rotator" if rotator.is_some() => {
                return Err("name one rotator, with --rotctld or --rotator".into());
            }
            "--rotctld" => {
                let addr = parse_addr(&value(&args, &mut index, arg)?)?;
                rotator = Some(RotatorLink::Rotctld(addr));
            }
            "--rotator" => {
                let text = value(&args, &mut index, arg)?;
                rotator = Some(match text.strip_prefix("pst:") {
                    Some(addr) => {
                        let addr = parse_addr(addr)?;
                        fathom_rig::pstrotator::Client::new(addr).map_err(|err| err.to_string())?;
                        RotatorLink::PstRotator(addr)
                    }
                    None => RotatorLink::Port(text.parse()?),
                });
            }
            "--app" => {
                let app = fathom_stationd::apps::place(&value(&args, &mut index, arg)?)?;
                config.apps.push(app);
            }
            "--ampctld" => {
                config.ampctld = Some(parse_addr(&value(&args, &mut index, arg)?)?);
            }
            "--rotator-limits" => {
                rotator_limits = Some(parse_limits(&value(&args, &mut index, arg)?)?);
            }
            "--uplink-vfo" => {
                let vfo = value(&args, &mut index, arg)?;
                if !["VFOA", "VFOB", "Main", "Sub"].contains(&vfo.as_str()) {
                    return Err("--uplink-vfo is VFOA, VFOB, Main or Sub".into());
                }
                config.uplink_vfo = vfo;
            }
            "--antennas" => {
                config.antennas = sockets(&value(&args, &mut index, arg)?)?;
            }
            "--second-vfo" => {
                config.second_vfo = value(&args, &mut index, arg)?;
                if !["VFOA", "VFOB", "Main", "Sub"].contains(&config.second_vfo.as_str()) {
                    return Err("--second-vfo is VFOA, VFOB, Main or Sub".into());
                }
            }
            "--gateway" => gateway = Some(parse_addr(&value(&args, &mut index, arg)?)?),
            "--gateway-announce" => gateway_announce = true,
            "--gateway-receive" => {
                gateway_receive = Some(parse_addr(&value(&args, &mut index, arg)?)?);
            }
            "--gateway-dir" => gateway_dir = Some(value(&args, &mut index, arg)?),
            "--gateway-controls" => {
                gateway_controls = Some(parse_addr(&value(&args, &mut index, arg)?)?);
            }
            "--interlock" => {
                let text = value(&args, &mut index, arg)?;
                config.interlocks.push(contact(&text)?);
            }
            "--other-computer" => {
                let text = value(&args, &mut index, arg)?;
                config.interlocks.push(other_computer(&text)?);
            }
            "--radio" => radio = Some(radio_name(&args, &mut index, arg)?),
            "--radios-dir" => radios_dir = Some(value(&args, &mut index, arg)?.into()),
            "--shares" => shares.push(radio_name(&args, &mut index, arg)?),
            "--tx-together" => together = true,
            "--follow" => follow = Some(radio_name(&args, &mut index, arg)?),
            "--rigctld-port" => {
                rigctld_port = Some(
                    value(&args, &mut index, arg)?
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port > 0)
                        .ok_or("rigctld-port is not a port")?,
                );
            }
            "--audio" => config.open_audio = true,
            "--audio-input" => {
                config.audio_input = Some(value(&args, &mut index, arg)?);
                config.open_audio = true;
            }
            "--audio-output" => {
                config.audio_output = Some(value(&args, &mut index, arg)?);
                config.open_audio = true;
            }
            "--name" => config.setup.name = label(&args, &mut index, arg)?,
            "--antenna" => config.setup.antenna = label(&args, &mut index, arg)?,
            "--amplifier" => config.setup.amplifier = label(&args, &mut index, arg)?,
            "--wsjtx-udp" => {
                config.wsjtx = Some(address_or(&args, &mut index, DEFAULT_UDP_PORT)?);
            }
            "--wsjtx-forward" => {
                let to = ForwardTo::parse(&value(&args, &mut index, arg)?)?;
                config.forward.push(to);
            }
            other => {
                return Err(format!(
                    "unknown option {other}. See fathom-stationd --help"
                ))
            }
        }
        index += 1;
    }
    if let (Some(RotatorLink::PstRotator(_)), Some(limits)) = (&rotator, &rotator_limits) {
        if limits.azimuth_deg.0 < 0.0 || limits.azimuth_deg.1 > 360.0 {
            return Err(
                "PstRotator counts the azimuth from 0 to 360. Set an overlap or a stop in the south in PstRotator itself"
                    .into(),
            );
        }
    }
    config.rotator = match (rotator, rotator_limits) {
        (Some(link), limits) => Some(RotatorConfig {
            link,
            limits: limits.unwrap_or_default(),
        }),
        (None, Some(_)) => return Err("--rotator-limits requires --rotctld or --rotator".into()),
        (None, None) => None,
    };
    config.gateway = match gateway {
        Some(listen) => {
            let mut options = fathom_gateway::Options::at(listen, gateway_dir.map(Into::into))?;
            options.announce = gateway_announce;
            options.receive = gateway_receive;
            options.controls = gateway_controls.unwrap_or(options.controls);
            if let Some(text) = options.problem() {
                return Err(text);
            }
            Some(options)
        }
        None if gateway_dir.is_some()
            || gateway_controls.is_some()
            || gateway_receive.is_some()
            || gateway_announce =>
        {
            return Err("gateway options require --gateway ADDR".into());
        }
        None => None,
    };
    let wants = follow.is_some() || together || !shares.is_empty();
    if wants && radio.is_none() {
        return Err("--shares, --tx-together and --follow need --radio NAME".into());
    }
    if rigctld_port.is_some() && !manage {
        return Err("--rigctld-port requires --manage-rigctld".into());
    }
    // One that may transmit takes part unasked, so that no other radio on
    // this computer transmits without knowing of it.
    if radio.is_some() || !config.passive_rx {
        let dir = match radios_dir.or_else(RadiosConfig::default_dir) {
            Some(dir) => dir,
            None => return Err("this user has no data folder. Name one with --radios-dir".into()),
        };
        let name = radio
            .or_else(|| Some(config.setup.name.clone()).filter(|name| is_name(name)))
            .unwrap_or_else(|| "Radio".into());
        config.radios = Some(RadiosConfig {
            shares,
            together,
            follow,
            ..RadiosConfig::new(dir, &name)
        });
    } else if radios_dir.is_some() {
        return Err("--radios-dir needs --radio NAME".into());
    }
    if gps_delay.is_some() {
        match &mut config.clock {
            ClockConfig::Gps { delay_ms, .. } => *delay_ms = gps_delay,
            _ => return Err("--gps-delay-ms needs --gps".into()),
        }
    }
    if gps_grid {
        match &mut config.clock {
            ClockConfig::Gps { grid, .. } => *grid = true,
            _ => return Err("--gps-grid needs --gps".into()),
        }
    }
    if !manage && (line.is_some() || key_by.is_some() || hamlib_set.is_some()) {
        return Err(
            "--line, --key-by and --hamlib-set need --manage-rigctld: the program that opens the port sets it up"
                .into(),
        );
    }
    if let Some(profile) = native {
        if manage || rigctld.is_some() || cat.is_some() || model.is_some() || !config.passive_rx {
            return Err(
                "--native is receive-only and cannot be combined with Hamlib options or --arm-tx"
                    .into(),
            );
        }
        let port = match (device, baud, bridge, network) {
            (None, None, None, Some(addr)) => {
                let file = network_login.ok_or("--network needs --network-login FILE")?;
                Port::Network(radio_login(addr, &file)?)
            }
            (Some(path), Some(baud), None, None) => Port::Serial {
                path: path.into(),
                baud,
            },
            (None, None, Some(addr), None) => Port::Bridge(addr),
            _ => {
                return Err(
                    "choose --device PATH --baud N, --cat-bridge ADDR or --network ADDR".into(),
                )
            }
        };
        let opts = Options {
            model: profile,
            port,
            civ_address,
        };
        opts.validate().map_err(|err| err.to_string())?;
        if config.scope {
            opts.check_scope().map_err(|err| err.to_string())?;
        }
        config.native = Some(opts);
        return Ok(Some(config));
    }
    if config.scope {
        return Err("--scope needs --native with an Icom radio that has a band scope".into());
    }
    if network.is_some() || network_login.is_some() {
        return Err("--network needs --native with an Icom radio".into());
    }
    if bridge.is_some() || (!manage && (baud.is_some() || civ_address.is_some())) {
        return Err("native CAT options require --native".into());
    }
    if config.rigctld_password.is_some() && rigctld.is_none() {
        return Err("--rigctld-password-file requires --rigctld ADDR".into());
    }
    if manage && rigctld.is_some() {
        return Err("choose either --rigctld or --manage-rigctld".into());
    }
    if let Some(backend) = cat {
        if manage || rigctld.is_some() || model.is_some() || device.is_some() {
            return Err("--cat names the whole radio link; drop --rigctld, --manage-rigctld, --model and --device".into());
        }
        config.rig = RigOptions {
            passive_rx: config.passive_rx,
            backend,
        };
        return Ok(Some(config));
    }
    if manage {
        config.manage_rigctld = true;
        let (ptt_type, ptt_device) = key_by.unwrap_or_default();
        let device = device.unwrap_or_default();
        let line: Vec<(&str, String)> = line.unwrap_or_default();
        no_line_twice(
            &line,
            &ptt_type,
            ptt_device.is_empty() || ptt_device == device,
        )?;
        let rigctld = RigctldConfig {
            model: model.unwrap_or(1),
            device,
            baud: baud.unwrap_or(0),
            civaddr: civ_address.map_or_else(String::new, |a| format!("0x{a:02X}")),
            ptt_type,
            ptt_device,
            extra: line
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .chain(hamlib_set)
                .collect::<Vec<_>>()
                .join(","),
            port: rigctld_port.unwrap_or(RigctldConfig::default().port),
            ..RigctldConfig::default()
        };
        rigctld.args()?;
        config.rig = RigOptions {
            passive_rx: config.passive_rx,
            backend: Backend::ManagedRigctld(rigctld),
        };
    } else if let Some(addr) = rigctld {
        config.rig = RigOptions {
            passive_rx: config.passive_rx,
            backend: Backend::Rigctld { addr },
        };
    }
    Ok(Some(config))
}

/// What `--line` can set, by Hamlib's names, with the values it knows.
const LINE: [(&str, &str, &[&str]); 6] = [
    ("data", "data_bits", &["5", "6", "7", "8"]),
    ("stop", "stop_bits", &["1", "2"]),
    (
        "parity",
        "serial_parity",
        &["None", "Odd", "Even", "Mark", "Space"],
    ),
    (
        "handshake",
        "serial_handshake",
        &["None", "XONXOFF", "Hardware"],
    ),
    ("rts", "rts_state", &["ON", "OFF", "Unset"]),
    ("dtr", "dtr_state", &["ON", "OFF", "Unset"]),
];

/// `stop=2,handshake=None,rts=OFF` as Hamlib's settings.
fn line_settings(text: &str) -> Result<Vec<(&'static str, String)>, String> {
    let mut all: Vec<(&'static str, String)> = Vec::new();
    for item in text.split(',') {
        let (name, wanted) = item.split_once('=').unwrap_or((item, ""));
        let Some((_, setting, values)) = LINE.iter().find(|(known, ..)| *known == name.trim())
        else {
            let known: Vec<_> = LINE.iter().map(|(known, ..)| *known).collect();
            return Err(format!("--line sets {}", known.join(", ")));
        };
        let value = values
            .iter()
            .find(|v| v.eq_ignore_ascii_case(wanted.trim()))
            .ok_or_else(|| format!("{name} is one of {}", values.join(", ")))?;
        if all.iter().any(|(there, _)| there == setting) {
            return Err(format!("{name} is there twice"));
        }
        all.push((setting, (*value).to_string()));
    }
    Ok(all)
}

/// Hamlib's own settings for a radio, as `name=value,name=value`. One with an
/// option of its own is refused, and so is one that opens a file or the
/// network.
fn hamlib_settings(text: &str) -> Result<String, String> {
    let pairs = RigctldConfig {
        extra: text.into(),
        ..RigctldConfig::default()
    }
    .conf_pairs()
    .map_err(|err| format!("--hamlib-set: {err}"))?;
    if pairs.is_empty() {
        return Err("--hamlib-set is NAME=VALUE, such as post_write_delay=5".into());
    }
    let mut all: Vec<(String, String)> = Vec::new();
    for (name, value) in pairs {
        let name = name.to_ascii_lowercase();
        let own = match name.as_str() {
            "civaddr" => Some("--civ-address"),
            "serial_speed" => Some("--baud"),
            "ptt_type" | "ptt_pathname" => Some("--key-by"),
            "rig_pathname" => Some("--device"),
            _ if LINE.iter().any(|(_, setting, _)| *setting == name) => Some("--line"),
            _ => None,
        };
        if let Some(own) = own {
            return Err(format!("{name} is set with {own}"));
        }
        if name.contains("pathname") || name.contains("multicast") {
            return Err(format!("--hamlib-set does not set {name}"));
        }
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(format!("{name} needs a value"));
        }
        if all.iter().any(|(there, _)| *there == name) {
            return Err(format!("{name} is there twice"));
        }
        all.push((name, value));
    }
    let all: Vec<_> = all.iter().map(|(n, v)| format!("{n}={v}")).collect();
    Ok(all.join(","))
}

/// `CAT`, or what else keys the radio and where: `RTS` and `DTR` also without
/// a port of their own, `CM108:/dev/hidraw0`, `GPIO:17`, `GPION:17` for a pin
/// that is low to key, and `PARALLEL:/dev/parport0`.
fn key_by_line(text: &str) -> Result<(String, String), String> {
    let (how, port) = text.split_once(':').unwrap_or((text, ""));
    let how = how.trim().to_ascii_uppercase();
    match (how.as_str(), port.trim()) {
        ("CAT", "") => Ok(("RIG".into(), String::new())),
        ("RTS" | "DTR", port) => Ok((how, port.into())),
        ("GPIO" | "GPION", pin) if pin.parse::<u16>().is_ok() => Ok((how, pin.into())),
        ("CM108" | "PARALLEL", port) if !port.is_empty() => Ok((how, port.into())),
        _ => Err(
            "--key-by is CAT, RTS, DTR, RTS:PORT, DTR:PORT, CM108:DEVICE, GPIO:PIN, GPION:PIN or PARALLEL:DEVICE"
                .into(),
        ),
    }
}

/// A line that keys must have no other work on the same port.
fn no_line_twice(line: &[(&str, String)], key_by: &str, same_port: bool) -> Result<(), String> {
    let has = |name: &str, value: Option<&str>| {
        line.iter()
            .any(|(n, v)| *n == name && value.is_none_or(|value| v == value))
    };
    let clash = match key_by {
        "RTS" => has("rts_state", None) || has("serial_handshake", Some("Hardware")),
        "DTR" => has("dtr_state", None),
        _ => false,
    };
    if clash && same_port {
        return Err(format!(
            "{key_by} keys the radio, so --line cannot use it on the same port"
        ));
    }
    Ok(())
}

fn set_clock(config: &mut Config, clock: ClockConfig) -> Result<(), String> {
    if config.clock != ClockConfig::None {
        return Err("choose one of --gps, --clock-audio and --clock-offset-ms".into());
    }
    config.clock = clock;
    Ok(())
}

/// A short name for people, shown on the panel.
fn label(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let text = value(args, index, flag)?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 60 || text.chars().any(char::is_control) {
        return Err(format!("{flag} is 1 to 60 letters"));
    }
    Ok(text.into())
}

/// `Amplifier=CTS:/dev/ttyUSB1`, or without the name.
fn contact(text: &str) -> Result<InterlockConfig, String> {
    let (name, rest) = wire_name(text, "The interlock")?;
    let (line, port) = rest.split_once(':').unwrap_or_default();
    let input = match line.trim().to_ascii_uppercase().as_str() {
        "CTS" => Input::Cts,
        "DSR" => Input::Dsr,
        "DCD" => Input::Dcd,
        _ => return Err("--interlock is CTS:PORT, DSR:PORT or DCD:PORT, or NAME=CTS:PORT".into()),
    };
    wire(name, End::Contact(input), port)
}

/// `Laptop=/dev/ttyUSB1`, or without the name.
fn other_computer(text: &str) -> Result<InterlockConfig, String> {
    let (name, port) = wire_name(text, "The other computer")?;
    wire(name, End::OtherComputer, port)
}

fn wire(name: String, end: End, port: &str) -> Result<InterlockConfig, String> {
    let port = port.trim();
    if port.is_empty() {
        return Err(format!("{name} needs a serial port"));
    }
    Ok(InterlockConfig {
        name,
        end,
        wire: Wire::Serial(port.into()),
    })
}

/// What the operator calls a wire, and the rest.
fn wire_name<'a>(text: &'a str, usual: &str) -> Result<(String, &'a str), String> {
    match text.split_once('=') {
        None => Ok((usual.into(), text)),
        Some((name, rest)) if is_name(name.trim()) => Ok((name.trim().into(), rest)),
        Some(_) => {
            Err("the name of an interlock is 1 to 32 letters, digits, spaces, - _ or .".into())
        }
    }
}

/// The name of a radio, or of something that radios share.
fn radio_name(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let name = value(args, index, flag)?;
    let name = name.trim();
    if is_name(name) {
        Ok(name.into())
    } else {
        Err(format!(
            "{flag} is 1 to 32 letters, digits, spaces, - _ or ."
        ))
    }
}

fn value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

/// The address after a flag, or loopback with the usual port when none is given.
fn address_or(args: &[String], index: &mut usize, port: u16) -> Result<SocketAddr, String> {
    match args.get(*index + 1) {
        Some(text) if !text.starts_with('-') && text.contains(':') => {
            *index += 1;
            parse_addr(text)
        }
        _ => Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
    }
}

fn parse_addr(text: &str) -> Result<SocketAddr, String> {
    text.parse().map_err(|_| format!("{text} is not host:port"))
}

/// `0-450,0-90`: azimuth, then elevation.
fn parse_limits(text: &str) -> Result<RotatorLimits, String> {
    let range = |text: &str, most: f64| {
        // The dash after a digit parts them. Any other is a minus sign.
        let dash = text
            .match_indices('-')
            .find(|(at, _)| text[..*at].ends_with(|c: char| c.is_ascii_digit()))?;
        let (low, high) = (&text[..dash.0], &text[dash.0 + 1..]);
        let (low, high) = (low.parse::<f64>().ok()?, high.parse::<f64>().ok()?);
        (low < high && low >= -180.0 && high <= most).then_some((low, high))
    };
    text.split_once(',')
        .and_then(|(azimuth, elevation)| {
            Some(RotatorLimits {
                azimuth_deg: range(azimuth, 540.0)?,
                elevation_deg: range(elevation, 180.0)?,
            })
        })
        .ok_or_else(|| format!("{text} is not rotator limits such as 0-360,0-90"))
}

fn print_help() {
    println!("{HELP}");
}

const HELP: &str = concat!(
    "fathom-stationd ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "\
Connects one radio, its sound card and its accessories to all Fathom apps.

The station only receives unless --arm-tx is given. It accepts connections from
this computer only, unless --gateway is given.

Usage:
  fathom-stationd [OPTIONS]
  fathom-stationd COMMAND

Examples:
  fathom-stationd --panel
      Start without a radio and open http://127.0.0.1:7310 to set one up
  fathom-stationd --panel --rigctld 127.0.0.1:4532
      Use a radio through a rigctld that is already running
  fathom-stationd --panel --manage-rigctld --model 3073 --device /dev/ttyUSB0
      Start rigctld for a radio on a serial port

Commands:
  setup list | save NAME OPTIONS | remove NAME
                       Saved setups. --arm-tx is never saved
  radios list | clear NAME | forget NAME
                       Radios on this computer. clear confirms that a radio is
                       not transmitting, forget removes it from the list
  gateway-link         Print a link to the page where you accept devices
  nearby ADDRESS       List gateways on the network of this computer's ADDRESS
  check-native OPTIONS Read frequency and mode from a --native radio once

Radio:
  --rigctld ADDR       Use a rigctld that is already running
  --rigctld-password-file FILE
                       File with the rigctld password on its first line
  --manage-rigctld     Start rigctld for the radio set by --model and --device
  --rigctld-port N     Port for the rigctld that --manage-rigctld starts
  --model N            Hamlib model number of the radio
  --device PATH        Serial port of the radio
  --baud N             Baud rate of the serial port. Required with --native
  --line SETTINGS      Serial settings for --manage-rigctld, such as
                       data=8,stop=2,parity=None,handshake=None,rts=OFF,dtr=OFF.
                       Settings you leave out use the Hamlib default
  --cat LINK           Connect by a link instead: rigctld:HOST:PORT,
                       kenwood:HOST:PORT, kenwood:/dev/ttyUSB0,9600,
                       xmlrpc:HOST:PORT or hamlib:MODEL[@DEVICE[,BAUD]].
                       HOST must be this computer
  --data-mode MODE     Radio mode to use for data. Default PKTUSB. Add bands
                       that differ: PKTUSB,80=PKTLSB,40=PKTLSB
  --second-vfo VFO     Also read the second VFO, and allow swapping the two:
                       VFOA, VFOB, Main or Sub. With rigctld it needs --arm-tx,
                       because the station first checks that the radio is not
                       transmitting
  --antennas LIST      Antenna inputs you can select on the panel, such as
                       1=Vertical,2=Beam. Needs rigctld

Radio without Hamlib (experimental, receive only):
  --list-native        List the supported radios
  --native PROFILE     Use one of them. Cannot be combined with --arm-tx
  --cat-bridge ADDR    Connect through a TCP bridge on this computer instead of
                       a serial port
  --network ADDR       Connect to an Icom radio on your network by its address,
                       such as 192.168.1.20. Its control port is 50001 unless
                       you add another. Needs --network-login
  --network-login FILE
                       File with the radio's network user on its first line and
                       the password on its second
  --civ-address HEX    CI-V address of an Icom radio, such as 94
  --scope              Show the band scope of an Icom radio on the panel. Needs
                       115200 baud or --network

Transmitting:
  --arm-tx             Allow apps to transmit. Off by default
  --max-key-ms N       Longest transmission in milliseconds. Default 120000
  --key-by HOW         How --manage-rigctld switches to transmit: CAT, RTS or
                       DTR, or RTS:PORT or DTR:PORT for a separate serial port.
                       Also CM108:/dev/hidraw0 for a USB sound device with a
                       transmit pin, GPIO:17 or GPION:17 for a pin of a small
                       computer, and PARALLEL:DEVICE. Default is the Hamlib
                       setting for the model
  --interlock WIRE     Transmit only while a serial input line is on, such as
                       Amplifier=CTS:/dev/ttyUSB1. Also DSR: and DCD:. Can be
                       repeated
  --other-computer P   Take turns transmitting with a station on another
                       computer, connected by a null modem cable at serial port
                       P, or NAME=P. Both stations need this option

Audio:
  --audio              Use the default sound input and output
  --audio-input NAME   Use this sound input
  --audio-output NAME  Use this sound output

Antenna rotator and amplifier:
  --rotctld ADDR       Use a rotctld that is already running, such as
                       127.0.0.1:4533. The antenna turns only for an app you
                       allow
  --rotator P:PORT,BAUD
                       Use a rotator controller on a serial port, such as
                       gs232b:/dev/ttyUSB1,9600. P is gs232a, gs232b,
                       easycomm2, rot1prog, rot2prog or md01
  --rotator pst:ADDR   Use PstRotator on this computer with its UDP Control
                       turned on, such as pst:127.0.0.1:12000
  --rotator-limits L   Allowed azimuth and elevation. Default 0-360,0-90. Use
                       -180-180,0-90 for a rotator with its stop in the south
  --uplink-vfo VFO     VFO that a satellite app may set for transmit: VFOA,
                       VFOB, Main or Sub. Default VFOB. Needs --arm-tx and
                       rigctld. The app cannot start a transmission with it
  --ampctld ADDR       Use an ampctld that is already running, such as
                       127.0.0.1:4531. The amplifier follows the band. Only you
                       can switch it to operate, on the panel

Clock:
  --gps DEVICE[,BAUD]  Compare the computer clock with a GPS receiver. Default
                       9600 baud
  --gps-grid           Give the GPS grid square to the apps on this computer
  --gps-delay-ms N     Delay of the times that the receiver sends. The panel
                       shows it while the network keeps the clock right
  --clock-audio NAME   Compare with the WWV or WWVH time signal on this sound
                       input, or on `default`. Tune the receiver yourself
  --clock-offset-ms N  Enter the clock error by hand

Panel and saved setups:
  --panel [ADDR]       Show the station in a browser on this computer. Default
                       127.0.0.1:7310
  --name NAME          Name of this station on the panel
  --antenna NAME       Name of the antenna on the panel. For information only
  --amplifier NAME     Name of the amplifier on the panel. For information only
  --app NAME=PATH      Where to find logger, cw or digital if the panel cannot,
                       such as an AppImage. Can be repeated
  --setup NAME         Start with a saved setup. Other options are added to it
  --setups FILE        File that holds the saved setups

Several radios on one computer:
  --radio NAME         Name of this radio. Each radio has its own station and
                       --listen address. Only one transmits at a time. Always
                       on with --arm-tx
  --shares NAME        Something this radio shares with another, such as an
                       antenna. Can be repeated
  --tx-together        Allow transmitting at the same time as another radio
                       that has this option, on another band and with nothing
                       shared. Never saved in a setup
  --follow NAME        Follow the frequency and mode of another radio, until you
                       tune this one yourself
  --radios-dir DIR     Folder where the stations find each other

Other devices on your network:
  --gateway ADDR       Let devices you accept see the station at this private
                       address, such as 192.168.1.20:7320. Off by default
  --gateway-controls A Page where you accept devices, on this computer only.
                       Default 127.0.0.1:7321
  --gateway-announce   Let computers on the network find the gateway. Sends its
                       address and port, but no name or callsign
  --gateway-receive A  Receive stream that devices you choose can hear, such as
                       127.0.0.1:7312 for FathomSDR
  --gateway-dir DIR    Folder for the accepted devices

Other programs:
  --listen ADDR        Address for the Fathom apps. Default 127.0.0.1:7311
  --wsjtx-udp [ADDR]   Receive WSJT-X UDP messages. Default 127.0.0.1:2237. Use
                       a group such as 239.255.0.1:2237 if another program on
                       this computer listens too
  --wsjtx-forward [NAME=]ADDR:PORT
                       Forward decoder reports to a clock or display on this
                       computer or a private network. Contacts and requests are
                       not forwarded. Can be repeated

  -h, --help           Show this help
  -V, --version        Show the version"
);

#[cfg(test)]
mod tests {
    use super::*;
    fn args(text: &str) -> Result<Config, String> {
        parse(text.split_whitespace().map(String::from))?.ok_or("unexpected help".into())
    }

    #[test]
    fn interlocks_name_a_line_and_a_port() {
        let wires = |text: &str| {
            args(text).map(|config| {
                let all = config.interlocks.into_iter();
                all.map(|i| (i.name, i.end)).collect::<Vec<_>>()
            })
        };
        let all = "--interlock Amplifier=cts:/dev/x --interlock DCD:/dev/y --other-computer Laptop=COM3 --other-computer /dev/z";
        assert_eq!(
            wires(all).unwrap(),
            [
                ("Amplifier".into(), End::Contact(Input::Cts)),
                ("The interlock".into(), End::Contact(Input::Dcd)),
                ("Laptop".into(), End::OtherComputer),
                ("The other computer".into(), End::OtherComputer),
            ]
        );
        for wrong in [
            "--interlock /dev/x",
            "--interlock RI:/dev/x",
            "--interlock CTS:",
            "--interlock =CTS:/dev/x",
            "--other-computer Laptop=",
        ] {
            assert!(wires(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_panel_is_off_until_asked_for() {
        assert_eq!(args("--audio").unwrap().panel, None);
        let panel = |text: &str| args(text).unwrap().panel.unwrap().to_string();
        assert_eq!(panel("--panel --audio"), "127.0.0.1:7310");
        assert_eq!(panel("--panel [::1]:9000"), "[::1]:9000");
        // Every program of the suite can run at once on its default port.
        for port in [fathom_ipc::DEFAULT_PORT, fathom_stream::DEFAULT_PORT] {
            assert_ne!(fathom_stationd::DEFAULT_PANEL_PORT, port);
        }
    }

    #[test]
    fn a_radio_that_may_transmit_takes_part_unasked() {
        assert_eq!(args("--audio").unwrap().radios, None);
        let radios = |text: &str| args(text).unwrap().radios.unwrap();
        assert_eq!(radios("--arm-tx --radios-dir /r").name, "Radio");
        assert_eq!(
            radios("--arm-tx --radios-dir /r --name Shack").name,
            "Shack"
        );
        assert_eq!(
            radios("--arm-tx --radios-dir /r --name Bj:rn").name,
            "Radio"
        );
        let all =
            radios("--radio Second --radios-dir /r --shares Tower --shares Amp --follow Main");
        assert_eq!(all.shares, ["Tower", "Amp"]);
        assert_eq!(all.follow.as_deref(), Some("Main"));
        assert!(!all.together);
        for bad in [
            "--shares Tower",
            "--follow Main",
            "--tx-together",
            "--radio a/b --radios-dir /r",
            "--radios-dir /r",
            "--radio A --radios-dir /r --rigctld-port 4534",
        ] {
            assert!(args(bad).is_err(), "{bad}");
        }
        let managed = args("--manage-rigctld --rigctld-port 4534").unwrap();
        assert!(matches!(
            managed.rig.backend,
            Backend::ManagedRigctld(RigctldConfig { port: 4534, .. })
        ));
    }

    #[test]
    fn a_radio_has_its_own_port_settings_and_key() {
        let rigctld = |text: &str| match args(&format!("--manage-rigctld {text}"))?.rig.backend {
            Backend::ManagedRigctld(rigctld) => Ok::<_, String>(rigctld.args().unwrap().join(" ")),
            _ => unreachable!(),
        };
        assert_eq!(
            rigctld("--model 3073 --device /dev/x --baud 19200 --civ-address 94 --line stop=2,handshake=none,rts=off --key-by dtr").unwrap(),
            "-m 3073 -r /dev/x -s 19200 -c 0x94 -P DTR -T 127.0.0.1 -t 4532 --set-conf=stop_bits=2,serial_handshake=None,rts_state=OFF"
        );
        assert!(
            rigctld("--device /dev/x --key-by RTS:/dev/y --line handshake=hardware")
                .unwrap()
                .contains("-P RTS -p /dev/y")
        );
        for (how, args) in [
            ("CM108:/dev/hidraw0", "-P CM108 -p /dev/hidraw0"),
            ("gpio:17", "-P GPIO -p 17"),
            ("GPION:17", "-P GPION -p 17"),
            ("PARALLEL:/dev/parport0", "-P PARALLEL -p /dev/parport0"),
        ] {
            let all = rigctld(&format!("--key-by {how}")).unwrap();
            assert!(all.contains(args), "{all}");
        }
        assert!(
            rigctld("--line rts=unset --hamlib-set post_write_delay=5,ptt_bitnum=3")
                .unwrap()
                .ends_with("--set-conf=rts_state=Unset,post_write_delay=5,ptt_bitnum=3")
        );
        assert!(!rigctld("").unwrap().contains("-P"));
        for bad in [
            "--line stop",
            "--line speed=9600",
            "--line stop=1,stop=2",
            "--line rts=off,ptt_type=RTS",
            "--key-by VOX",
            "--key-by CM108",
            "--key-by GPIO:x",
            "--hamlib-set retry",
            "--hamlib-set ptt_type=RTS",
            "--hamlib-set rts_state=ON",
            "--hamlib-set multicast_data_addr=224.0.0.1",
            "--hamlib-set dcd_pathname=/x",
            "--hamlib-set retry=1,retry=2",
            "--key-by CAT:/dev/y",
            "--key-by RTS --line handshake=hardware",
            "--key-by RTS --line rts=off",
            "--device /dev/x --key-by DTR:/dev/x --line dtr=on",
            "--data-mode CW",
        ] {
            assert!(rigctld(bad).is_err(), "{bad}");
        }
        assert!(args("--key-by RTS").is_err() && args("--line stop=2").is_err());
        // Choosing how to key does not allow it.
        assert!(args("--manage-rigctld --key-by RTS").unwrap().passive_rx);
    }

    #[test]
    fn a_saved_setup_is_put_in_place_and_never_arms() {
        let dir = std::env::temp_dir().join(format!("fathom-setup-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("s.json");
        let words = |text: &str| {
            text.split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let check = |o: &[String]| parse(o.to_vec()).map(|_| ());
        let shack = "--cat rigctld:127.0.0.1:4532 --antenna Dipole --audio-input USB";
        setups::save(&file, "Shack", &words(shack), check).unwrap();
        // One that would not start is not kept.
        assert!(setups::save(&file, "Bad", &words("--gps"), check).is_err());
        let run = |text: &str| {
            let mut all = words(text);
            all.extend(["--setups".into(), file.display().to_string()]);
            parse(expand(all)?)?.ok_or_else(|| "help".to_string())
        };
        let config = run("--setup Shack --panel --amplifier None").unwrap();
        assert_eq!(config.setup.name, "Shack");
        assert_eq!(config.setup.antenna, "Dipole");
        assert_eq!(config.setup.amplifier, "None");
        assert_eq!(config.audio_input.as_deref(), Some("USB"));
        assert!(config.passive_rx && config.open_audio && config.panel.is_some());
        assert!(!run("--setup Shack --arm-tx").unwrap().passive_rx);
        for bad in ["--setup Home", "--setup Shack --setup Shack", "--setup"] {
            assert!(run(bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn native_needs_one_explicit_passive_transport() {
        for opts in [
            "--native k3",
            "--native k3 --device COM3",
            "--native k3 --cat-bridge 192.0.2.1:1234",
            "--native k3 --device COM3 --baud 0",
            "--native k3 --device COM3 --baud 9600 --civ-address 94",
            "--native k3 --cat-bridge 127.0.0.1:1234 --arm-tx",
            "--native k3 --cat-bridge 127.0.0.1:1234 --manage-rigctld",
            "--native k3 --cat-bridge 127.0.0.1:1234 --rigctld 127.0.0.1:4532",
            "--native k3 --cat-bridge 127.0.0.1:1234 --device COM3 --baud 9600",
            "--baud 4800",
        ] {
            assert!(args(opts).is_err(), "{opts}");
        }
        let cfg = args("--native ic-7300 --device COM3 --baud 19200 --civ-address 0x94").unwrap();
        assert!(
            cfg.passive_rx
                && matches!(
                    cfg.native,
                    Some(Options {
                        civ_address: Some(0x94),
                        ..
                    })
                )
        );
        assert!(matches!(
            args("--rigctld 127.0.0.1:4532").unwrap().rig.backend,
            Backend::Rigctld { .. }
        ));
        let cat = args("--cat kenwood:/dev/ttyUSB0,4800").unwrap();
        assert!(cat.rig.passive_rx);
        assert!(matches!(
            cat.rig.backend,
            Backend::KenwoodSerial { ref path, baud: 4800 } if path == "/dev/ttyUSB0"
        ));
        assert!(args("--cat rigctld:192.0.2.1:4532")
            .unwrap_err()
            .contains("loopback"));
        assert!(args("--cat rigctld:127.0.0.1:4532 --rigctld 127.0.0.1:4532").is_err());
        for bad in [
            "--scope",
            "--native k3 --cat-bridge 127.0.0.1:7000 --scope",
            "--native ic-7100 --cat-bridge 127.0.0.1:7000 --scope",
            "--native ic-7300 --device COM3 --baud 19200 --scope",
        ] {
            assert!(args(bad).is_err(), "{bad}");
        }
        let file = std::env::temp_dir().join(format!("fathom-login-{}", std::process::id()));
        std::fs::write(&file, "operator\nnot a secret\n").unwrap();
        let login = format!("--network-login {}", file.display());
        for bad in [
            "--native ic-705 --network 192.168.1.20".to_string(),
            format!("--network 192.168.1.20 {login}"),
            format!("--native ic-705 --network 198.51.100.7 {login}"),
            format!("--native k4 --network 192.168.1.20 {login}"),
            format!("--native ic-705 --network 192.168.1.20 {login} --arm-tx"),
            format!("--native ic-705 --network 192.168.1.20 {login} --baud 19200"),
        ] {
            assert!(args(&bad).is_err(), "{bad}");
        }
        for (addr, port) in [("192.168.1.20", 50001), ("192.168.1.20:50011", 50011)] {
            let config = args(&format!("--native ic-705 --scope --network {addr} {login}"));
            let Some(Port::Network(login)) = config.unwrap().native.map(|n| n.port) else {
                panic!("not a network port");
            };
            assert_eq!((login.addr.port(), &*login.user), (port, "operator"));
        }
        let _ = std::fs::remove_file(&file);
        let scope = args("--scope --native ic-7300 --device COM3 --baud 115200");
        assert!(scope.unwrap().scope);
        assert!(args("--native k3 --cat-bridge 127.0.0.1:7000 --cat none").is_err());
        assert_eq!(
            args("--gps /dev/ttyACM0").unwrap().clock,
            ClockConfig::Gps {
                device: "/dev/ttyACM0".into(),
                baud: 9600,
                delay_ms: None,
                grid: false
            }
        );
        assert_eq!(
            args("--gps /dev/ttyACM0,4800").unwrap().clock,
            ClockConfig::Gps {
                device: "/dev/ttyACM0".into(),
                baud: 4800,
                delay_ms: None,
                grid: false
            }
        );
        assert_eq!(
            args("--clock-offset-ms -250").unwrap().clock,
            ClockConfig::Manual { offset_ms: -250 }
        );
        assert!(args("--gps /dev/ttyACM0 --clock-offset-ms 5").is_err());
        assert!(args("--clock-audio default --gps /dev/ttyACM0").is_err());
        let heard = |audio| ClockConfig::Broadcast { audio };
        assert_eq!(args("--clock-audio default").unwrap().clock, heard(None));
        let line = Some("Line".to_string());
        assert_eq!(args("--clock-audio Line").unwrap().clock, heard(line));
        assert!(matches!(
            args("--gps-grid --gps /dev/ttyACM0").unwrap().clock,
            ClockConfig::Gps { grid: true, .. }
        ));
        assert!(args("--gps-grid").is_err());
        assert!(matches!(
            args("--gps-delay-ms 240 --gps /dev/ttyACM0").unwrap().clock,
            ClockConfig::Gps {
                delay_ms: Some(240),
                ..
            }
        ));
        assert!(args("--gps-delay-ms 240").is_err());
        assert!(args("--gps-delay-ms 2001 --gps /dev/ttyACM0").is_err());
        assert!(args("--gps-grid --clock-offset-ms 5").is_err());
        assert!(args("--clock-offset-ms 99999999999").is_err());
        assert!(args("--gps /dev/ttyACM0,0").is_err());
        assert_eq!(args("").unwrap().uplink_vfo, "VFOB");
        assert_eq!(args("--uplink-vfo Sub").unwrap().uplink_vfo, "Sub");
        assert!(args("--uplink-vfo currVFO").is_err());
        let amplifier = args("--ampctld 127.0.0.1:4531").unwrap().ampctld;
        assert_eq!(amplifier, Some("127.0.0.1:4531".parse().unwrap()));
        let rotator = args("--rotctld 127.0.0.1:4533 --rotator-limits 0-450,5-90").unwrap();
        let limits = rotator.rotator.unwrap().limits;
        assert_eq!(limits.azimuth_deg, (0.0, 450.0));
        assert_eq!(limits.elevation_deg, (5.0, 90.0));
        let south = args("--rotctld 127.0.0.1:4533 --rotator-limits -180-180,-5-90").unwrap();
        let limits = south.rotator.unwrap().limits;
        assert_eq!(limits.azimuth_deg, (-180.0, 180.0));
        assert_eq!(limits.elevation_deg, (-5.0, 90.0));
        assert!(args("--rotator-limits 0-360,0-90").is_err());
        let own = args("--rotator gs232b:/dev/ttyUSB1,9600 --rotator-limits 0-450,0-90").unwrap();
        assert!(matches!(own.rotator.unwrap().link, RotatorLink::Port(_)));
        let pst = args("--rotator pst:127.0.0.1:12000 --rotator-limits 10-350,0-90").unwrap();
        assert!(matches!(
            pst.rotator.unwrap().link,
            RotatorLink::PstRotator(_)
        ));
        for bad in [
            "--rotator pst:192.0.2.1:12000",
            "--rotator pst:127.0.0.1:12000 --rotator-limits 0-450,0-90",
            "--rotator gs232b:/dev/ttyUSB1",
            "--rotator gs232b:192.0.2.1:4000",
            "--rotctld 127.0.0.1:4533 --rotator gs232b:/dev/ttyUSB1,9600",
        ] {
            assert!(args(bad).is_err(), "{bad}");
        }
        for bad in [
            "0-360",
            "360-0,0-90",
            "-360-0,0-90",
            "-,0-90",
            "0-999,0-90",
            "a-b,0-90",
            "0-360,NaN-90",
        ] {
            assert!(args(&format!("--rotctld 127.0.0.1:4533 --rotator-limits {bad}")).is_err());
        }
    }
}
