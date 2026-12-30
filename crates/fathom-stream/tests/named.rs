// SPDX-License-Identifier: GPL-2.0-or-later

//! Streams that are found by name.

use std::fs;
use std::path::PathBuf;

use fathom_stream::{find_stream, name_stream, named_streams, Payload, StreamOffer, StreamServer};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fathom-named-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn server(payload: Payload, rate: u32) -> StreamServer {
    StreamServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        vec![StreamOffer::new(payload, rate)],
    )
    .unwrap()
}

#[test]
fn eight_streams_are_listed_while_they_run() {
    let dir = Folder::new("eight");
    assert_eq!(named_streams(&dir.0).unwrap(), []);
    let mut running: Vec<_> = (1..=8)
        .map(|n| {
            let server = server(Payload::Audio, 8_000 * n);
            let kept = name_stream(&dir.0, &format!("Band {n}"), "test", &server).unwrap();
            (server, kept)
        })
        .collect();
    let all = named_streams(&dir.0).unwrap();
    assert_eq!(all.len(), 8);
    assert_eq!(
        (all[1].name.as_str(), all[1].audio),
        ("Band 2", Some(16_000))
    );
    assert_eq!(all[1].rate(Payload::Iq), None);
    let third = find_stream(&dir.0, " band 3 ").unwrap();
    assert_eq!(third.addr, running[2].0.local_addr());
    drop(running.remove(2));
    assert!(find_stream(&dir.0, "Band 3").is_err());
    assert_eq!(named_streams(&dir.0).unwrap().len(), 7);
}

#[test]
fn a_name_is_used_once_and_is_free_again_afterwards() {
    let dir = Folder::new("once");
    let one = server(Payload::Iq, 192_000);
    let kept = name_stream(&dir.0, "Shack", "test", &one).unwrap();
    let again = name_stream(&dir.0, "SHACK", "test", &one).unwrap_err();
    assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);
    drop(kept);
    name_stream(&dir.0, "SHACK", "test", &one).unwrap();
    for bad in ["", " a", "../a", "a/b", "-a", "a\nb", &"x".repeat(33)] {
        assert!(name_stream(&dir.0, bad, "test", &one).is_err(), "{bad:?}");
    }
}

#[test]
fn what_was_left_behind_or_changed_by_others_is_not_listed() {
    let dir = Folder::new("left");
    let one = server(Payload::Audio, 48_000);
    let _kept = name_stream(&dir.0, "CON", "test", &one).unwrap();
    let file = dir.0.join("s-con.json");
    let good = fs::read_to_string(&file).unwrap();
    assert_eq!(named_streams(&dir.0).unwrap().len(), 1);
    // As after a crash: the file is there and nobody holds the lock.
    fs::write(dir.0.join("s-gone.json"), good.replace("CON", "gone")).unwrap();
    fs::write(dir.0.join("s-gone.lock"), "").unwrap();
    assert_eq!(named_streams(&dir.0).unwrap().len(), 1);
    for bad in [
        good.replace("127.0.0.1", "192.168.1.9"),
        good.replace("CON", "other"),
        good.replace("\"test\"", "\"a\\u001b[2J\""),
        "{".into(),
        " ".repeat(5_000),
    ] {
        fs::write(&file, bad).unwrap();
        assert_eq!(named_streams(&dir.0).unwrap(), []);
    }
}
