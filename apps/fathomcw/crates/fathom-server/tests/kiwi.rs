//! Copying from a KiwiSDR, with a made-up one on this computer. Nobody's
//! receiver is ever asked.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use fathom_receivers::made_up::{lines, serve, tuned, Kiwi, KIWI};

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `CQ CQ DE K1ABC K1ABC` again and again, at 20 words a minute.
fn calling(at: f64) -> bool {
    static KEY: OnceLock<Vec<bool>> = OnceLock::new();
    let key = KEY.get_or_init(|| {
        let words = [
            "-.-. --.-",
            "-.-. --.-",
            "-.. .",
            "-.- .---- .- -... -.-.",
            "-.- .---- .- -... -.-.",
        ];
        let mut key = Vec::new();
        for word in words {
            for letter in word.split(' ') {
                for sign in letter.chars() {
                    key.extend(vec![true; if sign == '-' { 3 } else { 1 }]);
                    key.push(false);
                }
                key.extend([false; 2]);
            }
            key.extend([false; 4]);
        }
        key
    });
    key[(at / 0.06) as usize % key.len()]
}

#[test]
fn a_kiwisdr_is_copied_on_its_band() {
    let (addr, told) = serve(Kiwi {
        keyed: Some((7_032_000.0, calling)),
        ..KIWI
    });
    let dir = std::env::temp_dir().join(format!("fathom-kiwi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("empty.toml");
    std::fs::write(&config, "").unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let telnet = port.local_addr().unwrap().to_string();
    drop(port);
    let _running = Running(
        Command::new(env!("CARGO_BIN_EXE_fathom"))
            .args(["serve", "--config", config.to_str().unwrap()])
            .args(["--telnet", &telnet, "--iq-stream"])
            .arg(format!("kiwi://{addr},gain=40@7030"))
            .env("HOME", &dir)
            .env("XDG_DATA_HOME", &dir)
            .env_remove("FATHOM_KIWI_PASSWORD")
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let until = Instant::now() + Duration::from_secs(60);
    let mut to = loop {
        match TcpStream::connect(&telnet) {
            Ok(stream) => break stream,
            Err(err) => assert!(Instant::now() < until, "{err}"),
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    to.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    to.write_all(b"N0CALL\r\n").unwrap();
    let mut from = BufReader::new(to);
    let mut seen = String::new();
    while !seen
        .lines()
        .any(|line| line.contains("K1ABC") && line.contains("7032.0"))
    {
        assert!(Instant::now() < until, "{seen}");
        // A line cut by the timeout is continued by the next read.
        let _ = from.read_line(&mut seen);
    }
    assert_eq!(tuned(&told), ["7030.000"]);
    let told = lines(&told);
    assert!(told[0].ends_with("/SND FathomCW"), "{told:?}");
    assert!(
        told.iter().any(|line| line.ends_with("manGain=40")),
        "{told:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
