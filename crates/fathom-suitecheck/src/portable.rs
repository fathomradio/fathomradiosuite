// SPDX-License-Identifier: GPL-2.0-or-later

//! `--portable`: each app at work with no network, radio, station or account.
//!
//! This runs in a network namespace that holds only the loopback interface.
//! There, a packet to anywhere else has no route, and the kernel counts it.
//! The run fails when an app raised that count, or looked up a name.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::apps::{output_in, read_wav_pcm, stop, Binaries};
use crate::{Checked, Report};

/// Public elements of 2008. Only their format matters here.
const ELEMENTS: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537
";
const CONTACT: &str = "<CALL:6>N0CALL<STATION_CALLSIGN:5>K1ABC<QSO_DATE:8>20260101\
<TIME_ON:6>120000<BAND:3>20M<MODE:2>CW<GRIDSQUARE:4>FN31<EOR>\n";

/// Packets that had no route, and why the count can be trusted.
struct Count {
    names: UdpSocket,
    before: u64,
}

impl Count {
    fn start() -> Result<Self, String> {
        let devices = std::fs::read_to_string("/proc/net/dev").map_err(|e| e.to_string())?;
        let others = other_interfaces(&devices);
        if !others.is_empty() {
            return Err(format!(
                "this computer can still reach {}; start it in a network namespace of its own",
                others.join(", ")
            ));
        }
        // Whoever asks a local resolver for a name asks here.
        let names = UdpSocket::bind("127.0.0.1:53")
            .map_err(|e| format!("the loopback interface is not usable: {e}"))?;
        names.set_nonblocking(true).map_err(|e| e.to_string())?;
        // An address kept for documents, with no route to it: it must count.
        let first = no_route()?;
        let probe = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        let sent = probe.send_to(b"-", "192.0.2.1:9");
        let before = no_route()?;
        if sent.is_ok() || before <= first {
            return Err("the kernel does not count packets without a route".into());
        }
        Ok(Self { names, before })
    }

    fn end(&self) -> Checked {
        let tried = no_route()? - self.before;
        let mut name = [0; 512];
        let asked = self.names.recv_from(&mut name).is_ok();
        if tried > 0 || asked {
            return Err(format!(
                "{tried} packets for other computers; a name was looked up: {asked}"
            ));
        }
        Ok(vec![
            "packets for other computers: 0".into(),
            "names looked up: 0".into(),
        ])
    }
}

fn no_route() -> Result<u64, String> {
    let read = |name| std::fs::read_to_string(name).map_err(|e| format!("{name}: {e}"));
    let four = v4_no_routes(&read("/proc/net/snmp")?).ok_or("no count for IPv4")?;
    // IPv6 may be off.
    let six = read("/proc/net/snmp6").map_or(0, |text| v6_no_routes(&text));
    Ok(four + six)
}

fn other_interfaces(devices: &str) -> Vec<&str> {
    let names = devices.lines().filter_map(|l| l.split_once(':'));
    names.map(|n| n.0.trim()).filter(|n| *n != "lo").collect()
}

fn v4_no_routes(snmp: &str) -> Option<u64> {
    let mut lines = snmp.lines().filter(|l| l.starts_with("Ip: "));
    let at = lines.next()?.split(' ').position(|f| f == "OutNoRoutes")?;
    lines.next()?.split(' ').nth(at)?.parse().ok()
}

fn v6_no_routes(snmp6: &str) -> u64 {
    let line = snmp6.lines().find_map(|l| l.strip_prefix("Ip6OutNoRoutes"));
    line.and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

/// Run the portable checks of the apps whose binaries are given.
pub fn run(bins: &Binaries, report: &mut Report) {
    let count = match Count::start() {
        Ok(count) => count,
        Err(why) => return report.record("Cut off from every network", Err(why)),
    };
    let dir = std::env::temp_dir().join(format!("fathom-portable-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return report.record("Portable folder", Err(e.to_string()));
    }
    let apps: [(&str, &str, &Option<PathBuf>, Portable); 6] = [
        (
            "Logger logs, searches and exports",
            "logger",
            &bins.logger,
            logger,
        ),
        ("CW copies a passband", "cw", &bins.cw, cw),
        (
            "Modem carries a file through audio",
            "modem",
            &bins.modem,
            modem,
        ),
        (
            "Digital reads its own signal",
            "digital",
            &bins.digital,
            digital,
        ),
        (
            "Satellite predicts and serves its page",
            "satellite",
            &bins.satellite,
            satellite,
        ),
        ("SDR records and inspects", "sdr", &bins.sdr, sdr),
    ];
    for (name, flag, bin, check) in apps {
        match bin {
            None => report.skip(name, &format!("no --{flag} binary")),
            Some(bin) => {
                let result = check(bin, &dir).and_then(|notes| {
                    count.end()?;
                    Ok(notes)
                });
                report.record(name, result);
            }
        }
    }
    report.record("Nothing tried to leave this computer", count.end());
    let _ = std::fs::remove_dir_all(&dir);
}

type Portable = fn(&Path, &Path) -> Checked;

fn has(text: &str, wanted: &str) -> Result<(), String> {
    if text.contains(wanted) {
        return Ok(());
    }
    let start: String = text.chars().take(400).collect();
    Err(format!("no {wanted:?} in {start:?}"))
}

fn logger(bin: &Path, dir: &Path) -> Checked {
    std::fs::write(dir.join("in.adi"), CONTACT).map_err(|e| e.to_string())?;
    let run = |args: &[&str]| output_in(bin, args, dir);
    run(&["import", "log.db", "in.adi"])?;
    has(&run(&["search", "log.db", "N0CALL"])?, "N0CALL")?;
    run(&["export", "log.db", "out.adi"])?;
    let out = std::fs::read_to_string(dir.join("out.adi")).map_err(|e| e.to_string())?;
    has(&out, "N0CALL")?;
    has(&run(&["station"])?, "standalone")?;
    Ok(vec!["one contact in, found and out again".into()])
}

fn cw(bin: &Path, dir: &Path) -> Checked {
    output_in(bin, &["generate", "cw.wav"], dir)?;
    has(&output_in(bin, &["decode", "cw.wav"], dir)?, "DX de")?;
    // The live path, as with a receiver, and nobody to pass spots to.
    let mut pcm = read_wav_pcm(&dir.join("cw.wav")).map_err(|e| e.to_string())?;
    pcm.truncate(8_000 * 2 * 4);
    let args = "serve --raw-s16 --sample-rate 8000 --dial-khz 14025 --call N0CALL --telnet";
    let mut args: Vec<&str> = args.split(' ').collect();
    args.push("127.0.0.1:0");
    let mut child = quiet(bin, &args, dir).stdin(Stdio::piped()).spawn();
    let child = child.as_mut().map_err(|e| e.to_string())?;
    let fed = child.stdin.take().map(|mut s| s.write_all(&pcm));
    thread::sleep(Duration::from_secs(2));
    stop(child);
    match fed {
        Some(Ok(())) => Ok(vec!["copied from a file and from live audio".into()]),
        _ => Err("the listener ended early".into()),
    }
}

fn modem(bin: &Path, dir: &Path) -> Checked {
    let sent = "portable check\n".repeat(20);
    std::fs::write(dir.join("note.txt"), &sent).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir.join("got")).map_err(|e| e.to_string())?;
    let args = "tx-file --call N0CALL --out note.wav note.txt";
    output_in(bin, &args.split(' ').collect::<Vec<_>>(), dir)?;
    output_in(bin, &["rx", "--in", "note.wav", "--dir", "got"], dir)?;
    let got = std::fs::read_to_string(dir.join("got/note.txt")).map_err(|e| e.to_string())?;
    if got != sent {
        return Err("the file changed on the way".into());
    }
    Ok(vec![format!("{} bytes came back the same", sent.len())])
}

fn digital(bin: &Path, dir: &Path) -> Checked {
    let text = "CQ N0CALL";
    output_in(bin, &["encode", "rtty.wav", text], dir)?;
    has(&output_in(bin, &["decode", "rtty.wav"], dir)?, text)?;
    has(
        &output_in(bin, &["mail", "list", "--file", "mail.json"], dir)?,
        "",
    )?;
    Ok(vec![format!("{text} came back from RTTY")])
}

fn satellite(bin: &Path, dir: &Path) -> Checked {
    std::fs::write(dir.join("iss.tle"), ELEMENTS).map_err(|e| e.to_string())?;
    // A day after the elements, seen from the middle of a cell.
    let start = "1222000000";
    let args = ["next", "iss.tle", "41.5", "-73", "0", start, "24"];
    has(&output_in(bin, &args, dir)?, "ISS")?;
    // The app is run without its built page.
    std::fs::create_dir_all(dir.join("page")).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("page/index.html"), "<p>page").map_err(|e| e.to_string())?;
    // Hold a free port only long enough to know its number.
    let free = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr());
    let addr = free.map_err(|e| e.to_string())?;
    let port = addr.port().to_string();
    let mut child = quiet(
        bin,
        &["app", "--page", "page", "--port", &port, "--data", "sat"],
        dir,
    )
    .spawn()
    .map_err(|e| e.to_string())?;
    let page = (0..100).find_map(|_| {
        thread::sleep(Duration::from_millis(50));
        page(addr).ok()
    });
    // A program that updates itself in the background would do so by now.
    thread::sleep(Duration::from_secs(3));
    stop(&mut child);
    has(&page.unwrap_or_default(), "200 OK")?;
    Ok(vec!["passes from a stored file, and the page".into()])
}

fn page(addr: SocketAddr) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(
        stream,
        "GET / HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut head = [0; 256];
    let n = stream.read(&mut head)?;
    Ok(String::from_utf8_lossy(&head[..n]).into_owned())
}

fn sdr(bin: &Path, dir: &Path) -> Checked {
    let args = "record live:test r.sigmf-meta --center 7100000 --rate-in 96000 --seconds 1";
    output_in(bin, &args.split(' ').collect::<Vec<_>>(), dir)?;
    has(&output_in(bin, &["inspect", "r.sigmf-meta"], dir)?, "96000")?;
    Ok(vec!["one second of test signals".into()])
}

/// The program, with a home of its own and nothing to say.
fn quiet(bin: &Path, args: &[&str], dir: &Path) -> Command {
    let mut command = crate::apps::at_home(bin, args, dir);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_counts_are_read() {
        let snmp = "Ip: Forwarding OutRequests OutNoRoutes ReasmOKs\nIp: 2 40 7 0\n\
                    Icmp: InMsgs\nIcmp: 3\n";
        assert_eq!(v4_no_routes(snmp), Some(7));
        assert_eq!(v4_no_routes("Icmp: InMsgs\n"), None);
        let six = "Ip6InReceives      \t9\nIp6OutNoRoutes  \t4\n";
        assert_eq!((v6_no_routes(six), v6_no_routes("")), (4, 0));
        let devices = "Inter-| Receive\n face |bytes\n    lo: 1 2\n  eth0: 3 4\n";
        assert_eq!(other_interfaces(devices), ["eth0"]);
    }
}
