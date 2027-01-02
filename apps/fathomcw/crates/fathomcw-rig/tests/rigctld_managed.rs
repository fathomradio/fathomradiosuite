//! The managed rigctld: model list parsing across Hamlib releases, and, when a
//! rigctld program is installed, a real one started on the dummy rig and on
//! Hamlib's NET rigctl (network) model.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use fathomcw_rig::rigctld::{self, parse_model_list, Probe};
use fathomcw_rig::{Radio, RadioLink, RigctldConfig, RigctldManager};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()
}

#[test]
fn model_list_from_hamlib_4_5() {
    let models = parse_model_list(&fixture("rigctl-list-4.5.txt"));
    assert_eq!(models.len(), 12);
    let ic7300 = models.iter().find(|row| row.id == 3073).unwrap();
    assert_eq!(
        (ic7300.maker.as_str(), ic7300.model.as_str()),
        ("Icom", "IC-7300")
    );
    assert_eq!(ic7300.version, "20230109.10");
    assert_eq!(ic7300.status, "Stable");
    let field = models.iter().find(|row| row.id == 1025).unwrap();
    assert_eq!(field.model, "MARK-V Field FT-1000MP");
    let novfo = models.iter().find(|row| row.id == 6).unwrap();
    assert_eq!(novfo.model, "Dummy No VFO");
    // "(null)" in the macro column.
    let tmd710 = models.iter().find(|row| row.id == 2034).unwrap();
    assert_eq!(tmd710.model, "TM-D710(G)");
    assert_eq!(tmd710.status, "Stable");
    let adat = models.iter().find(|row| row.id == 29001).unwrap();
    assert_eq!(adat.maker, "ADAT www.adat.ch");
    assert_eq!(adat.model, "ADT-200A");
}

#[test]
fn model_list_from_hamlib_3_without_a_macro_column() {
    let models = parse_model_list(&fixture("rigctl-list-3.3.txt"));
    assert_eq!(
        models.iter().map(|row| row.id).collect::<Vec<_>>(),
        [1, 2, 1004, 2014, 3073, 25016]
    );
    let ic7300 = models.iter().find(|row| row.id == 3073).unwrap();
    assert_eq!(ic7300.status, "Untested");
    assert_eq!(ic7300.version, "0.7.1");
    let elektor = models.iter().find(|row| row.id == 25016).unwrap();
    assert_eq!(elektor.model, "Elektor 3/04");
}

#[test]
fn model_list_from_hamlib_1_2_with_windows_line_ends() {
    let models = parse_model_list(&fixture("rigctl-list-1.2.txt"));
    assert_eq!(models.len(), 3);
    let pro3 = models.iter().find(|row| row.id == 370).unwrap();
    assert_eq!(
        (
            pro3.maker.as_str(),
            pro3.model.as_str(),
            pro3.status.as_str()
        ),
        ("Icom", "IC-756PROIII", "Buggy")
    );
}

#[test]
fn model_list_survives_rows_out_of_line_and_chatter() {
    let models = parse_model_list(&fixture("rigctl-list-wide.txt"));
    assert_eq!(
        models.iter().map(|row| row.id).collect::<Vec<_>>(),
        [1, 9999, 10001]
    );
    let long = models.iter().find(|row| row.id == 9999).unwrap();
    assert_eq!(long.status, "Beta");
    assert_eq!(long.version, "20250101.0");
    assert_eq!(
        (long.maker.as_str(), long.model.as_str()),
        ("Long Maker Name", "A Model Name That Runs Past Its Column")
    );
    let gap = models.iter().find(|row| row.id == 10001).unwrap();
    assert_eq!(
        (gap.maker.as_str(), gap.model.as_str(), gap.status.as_str()),
        ("Maker", "Model With  Two Gaps", "New")
    );
}

#[test]
fn linked_library_lists_the_dummy_rig() {
    let models = fathomcw_rig::hamlib_models();
    assert!(models.len() > 100, "only {} models", models.len());
    let dummy = models.iter().find(|row| row.id == 1).unwrap();
    assert_eq!(dummy.maker, "Hamlib");
    assert_eq!(dummy.model, "Dummy");
    assert!(!dummy.status.is_empty());
}

/// A free port no other test in this run has been given: tests run in
/// parallel, and two of them on one port would see each other's rigctld.
fn free_port() -> u16 {
    static GIVEN: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());
    loop {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut given = GIVEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !given.contains(&port) {
            given.push(port);
            return port;
        }
    }
}

fn installed_rigctld() -> Option<String> {
    match rigctld::find_rigctld("") {
        Ok(path) => Some(path.display().to_string()),
        Err(_) => {
            eprintln!("rigctld is not installed; skipping the live test");
            None
        }
    }
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if ok() {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn rigctld_list_matches_the_parser() {
    let Some(path) = installed_rigctld() else {
        return;
    };
    let models = rigctld::list_models(std::path::Path::new(&path)).unwrap();
    assert!(models.len() > 100);
    assert!(models.iter().any(|row| row.id == 1 && row.model == "Dummy"));
    assert!(models
        .iter()
        .any(|row| row.id == 2 && row.model == "NET rigctl"));
    // Every row has a status word and a version.
    assert!(models
        .iter()
        .all(|row| !row.status.is_empty() && !row.version.is_empty()));
}

#[test]
fn dummy_rig_starts_answers_restarts_and_stops() {
    if installed_rigctld().is_none() {
        return;
    }
    let port = free_port();
    let manager = RigctldManager::new();
    let config = RigctldConfig {
        model: 1,
        listen: format!("127.0.0.1:{port}"),
        ..RigctldConfig::default()
    };
    let status = manager.start(config.clone(), Duration::from_secs(10));
    assert_eq!(status.state, "running", "{status:?}");
    assert!(status.ours);
    assert!(status.radio_ok, "{status:?}");
    assert!(
        status.version.as_deref().unwrap_or("").contains("Hamlib"),
        "{status:?}"
    );
    let pid = status.pid.unwrap();

    let mut radio = Radio::open(RadioLink::parse(&config.cat_link()).unwrap()).unwrap();
    radio.set_frequency_hz(7_025_000.0).unwrap();
    assert!((radio.frequency_hz().unwrap() - 7_025_000.0).abs() < 1.0);
    drop(radio);

    // Killed from outside: it is started again.
    kill(pid);
    wait_for("a restart", || {
        let now = manager.status();
        now.state == "running" && now.restarts >= 1 && now.pid.is_some_and(|new| new != pid)
    });

    manager.stop();
    assert_eq!(manager.status().state, "off");
    wait_for("the port to close", || {
        rigctld::probe("127.0.0.1", port) == Probe::Free
    });
}

#[test]
fn network_model_through_a_second_rigctld() {
    if installed_rigctld().is_none() {
        return;
    }
    // The "radio on the LAN" is itself a dummy rigctld; Fathom's rigctld
    // reaches it with Hamlib's NET rigctl model (2) and host:port.
    let lan_port = free_port();
    let lan = RigctldManager::new();
    let lan_status = lan.start(
        RigctldConfig {
            model: 1,
            listen: format!("127.0.0.1:{lan_port}"),
            ..RigctldConfig::default()
        },
        Duration::from_secs(10),
    );
    assert_eq!(lan_status.state, "running", "{lan_status:?}");

    let port = free_port();
    let manager = RigctldManager::new();
    let config = RigctldConfig {
        model: 2,
        device: format!("127.0.0.1:{lan_port}"),
        baud: 9600,
        listen: format!("127.0.0.1:{port}"),
        ..RigctldConfig::default()
    };
    assert!(!config.args().unwrap().contains(&"-s".to_string()));
    let status = manager.start(config.clone(), Duration::from_secs(10));
    assert_eq!(status.state, "running", "{status:?}");
    assert!(status.radio_ok, "{status:?}");
    let mut radio = Radio::open(RadioLink::parse(&config.cat_link()).unwrap()).unwrap();
    radio.set_frequency_hz(14_025_500.0).unwrap();
    drop(radio);
    // The dial moved on the radio behind it.
    let mut behind = Radio::open(RadioLink::Rigctld {
        host: "127.0.0.1".into(),
        port: lan_port,
    })
    .unwrap();
    assert!((behind.frequency_hz().unwrap() - 14_025_500.0).abs() < 1.0);
    manager.stop();
    lan.stop();
}

#[test]
fn an_existing_rigctld_is_used_and_never_stopped() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        // Answer every connection's frequency query, until told to stop.
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buf = [0_u8; 64];
            let n = stream.read(&mut buf).unwrap_or(0);
            if buf[..n].starts_with(b"quit") {
                break;
            }
            let _ = stream.write_all(b"14074000\n");
        }
    });
    let manager = RigctldManager::new();
    let status = manager.start(
        RigctldConfig {
            model: 3073,
            device: "COM3".into(),
            listen: format!("127.0.0.1:{port}"),
            ..RigctldConfig::default()
        },
        Duration::from_secs(5),
    );
    assert_eq!(status.state, "external", "{status:?}");
    assert!(!status.ours);
    assert_eq!(status.pid, None);
    manager.stop();
    // Still answering after the stop.
    assert_eq!(rigctld::probe("127.0.0.1", port), Probe::Rigctld);
    let mut quit = TcpStream::connect(("127.0.0.1", port)).unwrap();
    quit.write_all(b"quit\n").unwrap();
    server.join().unwrap();
}

#[test]
fn a_port_taken_by_another_program_is_reported() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Accepts and says nothing, like a program that is not rigctld.
    let _server = thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().take(4) {
            held.push(stream);
        }
        thread::sleep(Duration::from_secs(5));
    });
    let manager = RigctldManager::new();
    let status = manager.start(
        RigctldConfig {
            model: 1,
            listen: format!("127.0.0.1:{port}"),
            ..RigctldConfig::default()
        },
        Duration::from_secs(5),
    );
    assert_eq!(status.state, "failed", "{status:?}");
    assert!(status.error.unwrap().contains("in use by another program"));
}

#[test]
fn a_missing_program_is_reported() {
    let manager = RigctldManager::new();
    let status = manager.start(
        RigctldConfig {
            model: 1,
            listen: format!("127.0.0.1:{}", free_port()),
            path: "/nonexistent/hamlib/rigctld".into(),
            ..RigctldConfig::default()
        },
        Duration::from_secs(5),
    );
    assert_eq!(status.state, "failed");
    assert!(status.error.unwrap().contains("rigctld not found"));
    let status = manager.start(
        RigctldConfig {
            model: 1,
            listen: format!("127.0.0.1:{}", free_port()),
            path: "/bin/sh".into(),
            ..RigctldConfig::default()
        },
        Duration::from_secs(5),
    );
    assert_eq!(status.state, "failed");
    assert!(status.error.unwrap().contains("only rigctld"));
}

#[test]
fn a_radio_that_is_not_there_is_reported() {
    if installed_rigctld().is_none() {
        return;
    }
    let manager = RigctldManager::new();
    let config = RigctldConfig {
        model: 3073,
        device: "/dev/ttyFATHOM-missing".into(),
        baud: 115_200,
        listen: format!("127.0.0.1:{}", free_port()),
        ..RigctldConfig::default()
    };
    manager.start(config, Duration::from_secs(1));
    wait_for("a reason", || manager.status().error.is_some());
    let status = manager.status();
    let error = status.error.clone().unwrap();
    assert!(
        error.contains("not found") || error.contains("not responding"),
        "{status:?}"
    );
    assert!(!status.radio_ok);
    manager.stop();
}

#[cfg(unix)]
fn kill(pid: u32) {
    std::process::Command::new("kill")
        .arg("-9")
        .arg(pid.to_string())
        .status()
        .unwrap();
}

#[cfg(windows)]
fn kill(pid: u32) {
    std::process::Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .status()
        .unwrap();
}

/// Notes about started rigctlds go to a folder of this test run.
fn private_state_dir() {
    static DIR: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("fathom-rig-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Set once, before any test thread reads it.
        unsafe { std::env::set_var("FATHOM_STATE_DIR", &dir) };
    });
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
#[test]
fn a_rigctld_left_behind_by_fathom_is_replaced() {
    let Some(path) = installed_rigctld() else {
        return;
    };
    private_state_dir();
    let port = free_port();
    // As if an earlier run was killed: its rigctld (dummy) still runs, and
    // the note it wrote is still there.
    let mut old = std::process::Command::new(&path)
        .args(["-m", "1", "-T", "127.0.0.1", "-t", &port.to_string()])
        .spawn()
        .unwrap();
    wait_for("the old rigctld", || {
        rigctld::probe("127.0.0.1", port) == Probe::Rigctld
    });
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let dir = std::env::var("FATHOM_STATE_DIR").unwrap();
    std::fs::write(
        format!("{dir}/rigctld-{port}.pid"),
        format!("{}\n{path}\n{}\n", old.id(), gone.id()),
    )
    .unwrap();

    let manager = RigctldManager::new();
    let status = manager.start(
        RigctldConfig {
            model: 6,
            listen: format!("127.0.0.1:{port}"),
            ..RigctldConfig::default()
        },
        Duration::from_secs(10),
    );
    assert_eq!(status.state, "running", "{status:?}");
    assert!(status.ours);
    assert_ne!(status.pid, Some(old.id()));
    // The old one was stopped, and the new one runs the new model.
    let _ = old.wait();
    assert!(!alive(old.id()));
    manager.stop();
    assert!(!std::path::Path::new(&format!("{dir}/rigctld-{port}.pid")).exists());
}

#[test]
fn an_existing_rigctld_for_another_model_is_used_with_a_warning() {
    if installed_rigctld().is_none() {
        return;
    }
    private_state_dir();
    let port = free_port();
    let first = RigctldManager::new();
    let status = first.start(
        RigctldConfig {
            model: 1,
            listen: format!("127.0.0.1:{port}"),
            ..RigctldConfig::default()
        },
        Duration::from_secs(10),
    );
    assert_eq!(status.state, "running", "{status:?}");
    // A second manager (another app) asks for model 6 on the same address.
    let second = RigctldManager::new();
    let status = second.start(
        RigctldConfig {
            model: 6,
            listen: format!("127.0.0.1:{port}"),
            ..RigctldConfig::default()
        },
        Duration::from_secs(10),
    );
    assert_eq!(status.state, "external", "{status:?}");
    assert!(status.radio_ok, "{status:?}");
    let warning = status.warning.unwrap_or_default();
    assert!(warning.contains("model 1, not 6"), "{warning}");
    second.stop();
    first.stop();
}

#[test]
fn an_unknown_model_fails_once_with_a_reason() {
    if installed_rigctld().is_none() {
        return;
    }
    private_state_dir();
    let manager = RigctldManager::new();
    let status = manager.start(
        RigctldConfig {
            model: 99_999,
            listen: format!("127.0.0.1:{}", free_port()),
            ..RigctldConfig::default()
        },
        Duration::from_secs(10),
    );
    assert_eq!(status.state, "failed", "{status:?}");
    assert_eq!(status.restarts, 0);
    assert!(status
        .error
        .unwrap_or_default()
        .contains("no radio model 99999"),);
}
