// SPDX-License-Identifier: GPL-2.0-or-later

//! Scenarios that run the suite apps' own binaries.
//!
//! FathomLogger and FathomCW find the station only on its default address,
//! so these scenarios listen on `127.0.0.1:7311` and are skipped when that
//! port is in use. FathomModem and FathomDigital are told the address.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::SuiteEvent;
use fathom_rig::rigctld::fake::FakeRigctld;

use crate::{
    observer, ptt_commands, station, station_on, trace_summary, wait_until, Checked, Report,
};

/// Paths to the app binaries. A missing path skips that app.
#[derive(Clone, Debug, Default)]
pub struct Binaries {
    /// `fathomlogger`.
    pub logger: Option<PathBuf>,
    /// FathomCW's `fathom` listener.
    pub cw: Option<PathBuf>,
    /// `fathommodem`.
    pub modem: Option<PathBuf>,
    /// `fathomdigital`.
    pub digital: Option<PathBuf>,
    /// `fathomsatellite`, for the portable check.
    pub satellite: Option<PathBuf>,
    /// `fathomsdr`, for the portable check.
    pub sdr: Option<PathBuf>,
}

fn default_station() -> SocketAddr {
    fathom_client::default_addr()
}

fn port_free(addr: SocketAddr) -> bool {
    std::net::TcpListener::bind(addr).is_ok()
}

/// Run the app scenarios whose binaries are given; skip the rest.
pub fn run(bins: &Binaries, report: &mut Report) {
    let shared_port = port_free(default_station());
    match &bins.logger {
        None => report.skip("Logger station status", "no --logger binary"),
        Some(_) if !shared_port => report.skip("Logger station status", "127.0.0.1:7311 is in use"),
        Some(bin) => report.record("Logger station status", logger_status(bin)),
    }
    match &bins.cw {
        None => report.skip("CW spots on the bus", "no --cw binary"),
        Some(_) if !shared_port => report.skip("CW spots on the bus", "127.0.0.1:7311 is in use"),
        Some(bin) => report.record("CW spots on the bus", cw_spots(bin)),
    }
    match &bins.modem {
        None => {
            for name in [
                "Modem rig-status is passive",
                "Modem keys through the station lease",
                "Modem rigctld PTT refused while a station runs",
                "Modem station PTT refused with no station",
            ] {
                report.skip(name, "no --modem binary");
            }
        }
        Some(bin) => {
            report.record("Modem rig-status is passive", modem_rig_status(bin));
            report.record(
                "Modem keys through the station lease",
                modem_station_lease(bin),
            );
            report.record(
                "Modem rigctld PTT refused while a station runs",
                modem_refuses_rigctld(bin),
            );
            report.record(
                "Modem station PTT refused with no station",
                modem_no_station(bin),
            );
        }
    }
    let scenarios: [(&str, Scenario); 4] = [
        ("Digital keys through the station lease", digital_lease),
        ("Digital send refused in passive receive", digital_passive),
        ("Digital send refused with no station", digital_no_station),
        ("Digital interrupted while keyed", digital_interrupted),
    ];
    for (name, scenario) in scenarios {
        match &bins.digital {
            None => report.skip(name, "no --digital binary"),
            Some(bin) => report.record(name, scenario(bin)),
        }
    }
}

/// A check of one app binary.
type Scenario = fn(&Path) -> Checked;

/// `fathomdigital send` with no sound device.
fn digital_send(bin: &Path, text: &str, station: SocketAddr, more: &[&str]) -> Command {
    let mut command = Command::new(bin);
    command
        .args(["send", text, "--output", "none", "--station"])
        .arg(station.to_string())
        .args(more)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn finish(command: &mut Command) -> Result<(bool, String), String> {
    let out = command.output().map_err(|e| format!("start: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text.trim().replace('\n', "; ")))
}

fn sets(fake: &FakeRigctld) -> Vec<String> {
    ptt_commands(fake)
        .into_iter()
        .filter(|c| c.starts_with("T ") && c != "T 0")
        .collect()
}

/// `fathomdigital send` keys once through the station and unkeys.
///
/// # Errors
///
/// What failed.
pub fn digital_lease(bin: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_secs(20)).map_err(|e| e.to_string())?;
    let (ok, text) = finish(&mut digital_send(bin, "N0CALL", running.addr(), &[]))?;
    let unkeyed = wait_until(Duration::from_secs(3), || !fake.state().ptt).is_some();
    let keys = sets(&fake);
    if !ok || !unkeyed || keys.len() != 1 {
        return Err(format!("{text}; keyed {keys:?}; unkeyed {unkeyed}"));
    }
    Ok(vec![text, format!("keyed once with {}", keys[0])])
}

/// A passive station refuses, and the rigctld named beside it is not keyed.
///
/// # Errors
///
/// What failed.
pub fn digital_passive(bin: &Path) -> Checked {
    let (fake, other) = (FakeRigctld::start(), FakeRigctld::start());
    let running = station(&fake, false, Duration::from_secs(20)).map_err(|e| e.to_string())?;
    let named = other.addr().to_string();
    let mut command = digital_send(bin, "N0CALL", running.addr(), &["--rigctld", &named]);
    let (ok, text) = finish(&mut command)?;
    let ptt = [ptt_commands(&fake), ptt_commands(&other)].concat();
    if ok || !ptt.is_empty() {
        return Err(format!("not refused: {text}; {ptt:?}"));
    }
    Ok(vec![text])
}

/// With no station and no named rigctld there is no transmitter.
///
/// # Errors
///
/// What failed.
pub fn digital_no_station(bin: &Path) -> Checked {
    let free = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = free.local_addr().map_err(|e| e.to_string())?;
    drop(free);
    let (ok, text) = finish(&mut digital_send(bin, "N0CALL", addr, &[]))?;
    if ok || !text.contains("no transmitter") {
        return Err(format!("not refused: {text}"));
    }
    Ok(vec![text])
}

/// SIGTERM while keyed unkeys the radio, long before the message would end.
///
/// # Errors
///
/// What failed.
pub fn digital_interrupted(bin: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_secs(60)).map_err(|e| e.to_string())?;
    let text = "N0CALL ".repeat(20);
    let mut child = digital_send(bin, &text, running.addr(), &[])
        .spawn()
        .map_err(|e| format!("start {}: {e}", bin.display()))?;
    let keyed = wait_until(Duration::from_secs(10), || fake.state().ptt);
    let asked = Instant::now();
    stop(&mut child);
    let unkeyed = wait_until(Duration::from_secs(5), || !fake.state().ptt);
    match (keyed, unkeyed) {
        (Some(_), Some(_)) => Ok(vec![format!(
            "ended and unkeyed {} ms after SIGTERM",
            asked.elapsed().as_millis()
        )]),
        (None, _) => Err("the radio was never keyed".into()),
        (Some(_), None) => Err("the radio stayed keyed".into()),
    }
}

fn output(bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("run {}: {e}", bin.display()))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(text.trim().to_string())
}

/// `bin` in `dir`, which is also its home, so no real settings are touched.
pub(crate) fn at_home(bin: &Path, args: &[&str], dir: &Path) -> Command {
    // A relative path would be looked for in `dir`.
    let mut command = Command::new(std::fs::canonicalize(bin).unwrap_or_else(|_| bin.into()));
    command.args(args).current_dir(dir).env("HOME", dir);
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        command.env_remove(name);
    }
    command
}

/// What `bin` printed. It has to end well.
pub(crate) fn output_in(bin: &Path, args: &[&str], dir: &Path) -> Result<String, String> {
    let mut command = at_home(bin, args, dir);
    let (ok, text) = finish(command.stdin(Stdio::null()))?;
    if ok {
        Ok(text)
    } else {
        Err(format!("{}: {text}", args.first().unwrap_or(&"")))
    }
}

/// `fathomlogger station` says `connected` with a station and `standalone` without.
///
/// # Errors
///
/// What failed.
pub fn logger_status(bin: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let running = station_on(&fake, false, Duration::from_secs(10), default_station())
        .map_err(|e| e.to_string())?;
    let up = output(bin, &["station"])?;
    drop(running);
    let gone = wait_until(Duration::from_secs(3), || port_free(default_station()));
    if gone.is_none() {
        return Err("the station did not stop".into());
    }
    let down = output(bin, &["station"])?;
    if up != "connected" || down != "standalone" {
        return Err(format!("running: {up:?}; stopped: {down:?}"));
    }
    let ptt = ptt_commands(&fake);
    if !ptt.is_empty() {
        return Err(format!("PTT commands reached the radio: {ptt:?}"));
    }
    Ok(vec![
        format!("running: {up}"),
        format!("stopped: {down}"),
        "PTT commands and `t` queries: 0".into(),
    ])
}

/// The CW listener, fed its built-in test passband, puts confirmed spots on
/// the bus. The radio sees no PTT command.
///
/// # Errors
///
/// What failed.
pub fn cw_spots(bin: &Path) -> Checked {
    let dir = std::env::temp_dir().join(format!("fathom-suitecheck-cw-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let wav = dir.join("passband.wav");
    let made = output(bin, &["generate", wav.to_str().unwrap_or("passband.wav")])?;
    let pcm = read_wav_pcm(&wav).map_err(|e| format!("{made}: {e}"))?;
    let fake = FakeRigctld::start();
    let running = station_on(&fake, false, Duration::from_secs(10), default_station())
        .map_err(|e| e.to_string())?;
    let mut watch = observer(running.addr()).map_err(|e| e.to_string())?;
    let mut child = Command::new(bin)
        .args([
            "serve",
            "--raw-s16",
            "--sample-rate",
            "8000",
            "--dial-khz",
            "14025",
            "--call",
            "N0CALL",
            "--telnet",
            "127.0.0.1:0",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("start {}: {e}", bin.display()))?;
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let lines = thread::spawn(move || {
        BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
            .filter(|l| l.starts_with("DX de"))
            .count()
    });
    // Two passes of the passband at twice real time: 0.1 s of audio every 50 ms.
    let feeder = thread::spawn(move || {
        for _ in 0..2 {
            for chunk in pcm.chunks(1600) {
                if stdin.write_all(chunk).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    });
    let mut spots = Vec::new();
    let end = Instant::now() + Duration::from_secs(60);
    while !feeder.is_finished() && Instant::now() < end {
        if let Ok(Some(SuiteEvent::Spot { spot })) = watch.recv_timeout(Duration::from_millis(100))
        {
            spots.push(spot.call);
        }
    }
    let settle = Instant::now() + Duration::from_secs(3);
    while Instant::now() < settle {
        if let Ok(Some(SuiteEvent::Spot { spot })) = watch.recv_timeout(Duration::from_millis(100))
        {
            spots.push(spot.call);
        }
    }
    stop(&mut child);
    let telnet = lines.join().unwrap_or(0);
    let _ = std::fs::remove_dir_all(&dir);
    let ptt = ptt_commands(&fake);
    if spots.is_empty() {
        return Err(format!(
            "no spot reached the bus; {telnet} telnet spot lines"
        ));
    }
    if !ptt.is_empty() {
        return Err(format!("PTT commands reached the radio: {ptt:?}"));
    }
    spots.sort();
    spots.dedup();
    Ok(vec![
        format!("{telnet} telnet spot lines"),
        format!("calls on the bus: {}", spots.join(", ")),
        "PTT commands and `t` queries: 0".into(),
    ])
}

/// `fathommodem rig-status` reads the dial and mode and sends no PTT command
/// or `t` query.
///
/// # Errors
///
/// What failed.
pub fn modem_rig_status(bin: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let text = output(bin, &["rig-status", "--rigctld", &fake.addr().to_string()])?;
    if !text.contains("Frequency 14.100000 MHz") {
        return Err(format!("unexpected output: {text}"));
    }
    let ptt = ptt_commands(&fake);
    if !ptt.is_empty() {
        return Err(format!("PTT commands reached the radio: {ptt:?}"));
    }
    Ok(vec![
        format!("trace: {}", trace_summary(&fake)),
        "PTT commands and `t` queries: 0".into(),
    ])
}

/// `fathommodem serve --ptt station` keys the radio through the station for
/// a KISS frame, and unkeys it after.
///
/// # Errors
///
/// What failed.
pub fn modem_station_lease(bin: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_secs(20)).map_err(|e| e.to_string())?;
    let mut child = Command::new(bin)
        .args([
            "serve",
            "--audio",
            "null",
            "--ptt",
            "station",
            "--station",
            &running.addr().to_string(),
            "--port",
            "0",
            "--call",
            "K1AMXT",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("start {}: {e}", bin.display()))?;
    let banner = first_line(&mut child);
    let Some(kiss) = kiss_port(&banner) else {
        stop(&mut child);
        let mut err = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut err);
        }
        return Err(format!("serve did not start: {banner:?} {}", err.trim()));
    };
    let sent = TcpStream::connect(("127.0.0.1", kiss))
        .and_then(|mut s| s.write_all(b"\xc0\x00K1AMXT suite check\xc0").map(|()| s));
    if let Err(err) = sent {
        stop(&mut child);
        return Err(format!("KISS port {kiss}: {err}"));
    }
    let keyed = wait_until(Duration::from_secs(10), || fake.state().ptt);
    let unkeyed = keyed.and_then(|_| wait_until(Duration::from_secs(20), || !fake.state().ptt));
    stop(&mut child);
    let sets: Vec<String> = ptt_commands(&fake)
        .into_iter()
        .filter(|c| c.starts_with('T'))
        .collect();
    match (keyed, unkeyed) {
        (Some(k), Some(u)) => Ok(vec![
            format!("keyed {} ms after the KISS frame", k.as_millis()),
            format!("unkeyed after {} ms on the air", u.as_millis()),
            format!("PTT commands: {}", sets.join(", ")),
        ]),
        (None, _) => Err(format!(
            "the radio was never keyed: {}",
            trace_summary(&fake)
        )),
        (Some(_), None) => Err(format!("the radio stayed keyed: {sets:?}")),
    }
}

/// `fathommodem serve --ptt rigctld` is refused while a station owns the radio.
///
/// # Errors
///
/// What failed.
pub fn modem_refuses_rigctld(bin: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_secs(20)).map_err(|e| e.to_string())?;
    // An armed station sends its own `T 0` when it opens the radio.
    wait_until(Duration::from_secs(3), || {
        fake.state().commands.iter().any(|c| c == "f")
    });
    let before = fake.state().commands.len();
    let text = run_briefly(
        bin,
        &[
            "serve",
            "--audio",
            "null",
            "--ptt",
            "rigctld",
            "--rigctld",
            &fake.addr().to_string(),
            "--station",
            &running.addr().to_string(),
            "--port",
            "0",
            "--call",
            "K1AMXT",
        ],
    )?;
    if !text.contains("owns the radio") {
        return Err(format!("not refused: {text}"));
    }
    let ptt: Vec<String> = fake.state().commands[before..]
        .iter()
        .filter(|c| c.starts_with('T'))
        .cloned()
        .collect();
    if !ptt.is_empty() {
        return Err(format!("PTT commands while the modem ran: {ptt:?}"));
    }
    Ok(vec![text])
}

/// `fathommodem serve --ptt station` with no station running stops with an error.
///
/// # Errors
///
/// What failed.
pub fn modem_no_station(bin: &Path) -> Checked {
    let free = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = free.local_addr().map_err(|e| e.to_string())?;
    drop(free);
    let text = run_briefly(
        bin,
        &[
            "serve",
            "--audio",
            "null",
            "--ptt",
            "station",
            "--station",
            &addr.to_string(),
            "--port",
            "0",
            "--call",
            "K1AMXT",
        ],
    )?;
    if !text.contains("station at") {
        return Err(format!("not refused: {text}"));
    }
    Ok(vec![text])
}

/// Run for at most 5 s and return what it printed.
fn run_briefly(bin: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("start {}: {e}", bin.display()))?;
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    stop(&mut child);
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut text);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut text);
    }
    Ok(text.trim().to_string())
}

fn first_line(child: &mut Child) -> String {
    let mut line = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = BufReader::new(stdout).read_line(&mut line);
    }
    line
}

/// The KISS port from `K1AMXT: command 127.0.0.1:P, data D, KISS K, native N`.
fn kiss_port(banner: &str) -> Option<u16> {
    let after = banner.split("KISS ").nth(1)?;
    after
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// SIGTERM, then a kill if it lingers.
pub(crate) fn stop(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    let _ = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The 16-bit mono samples of a canonical WAV file, as raw bytes.
pub(crate) fn read_wav_pcm(path: &Path) -> std::io::Result<Vec<u8>> {
    let bytes = std::fs::read(path)?;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        if id == b"data" {
            let end = (at + 8 + len).min(bytes.len());
            return Ok(bytes[at + 8..end].to_vec());
        }
        at += 8 + len + (len & 1);
    }
    Err(std::io::Error::other("no data chunk"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kiss_port_is_read_from_the_banner() {
        let banner = "K1AMXT: command 127.0.0.1:37415, data 36097, KISS 33573, native 40645\n";
        assert_eq!(kiss_port(banner), Some(33573));
        assert_eq!(kiss_port("nothing"), None);
    }
}
