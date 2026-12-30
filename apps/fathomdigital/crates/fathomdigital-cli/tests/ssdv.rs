//! Pictures in packets on the command line.

use std::fs;
use std::process::{Command, Output};

use fathomdigital_modes::packet::{kiss, Frame};
use fathomdigital_modes::ssdv::made_up;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_picture_is_written_and_no_file_is_written_over() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-ssdv-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let mut sent = made_up("N0CALL", 7, 10, 8);
    sent.remove(1);
    fs::write(path("bytes"), sent.concat()).unwrap();
    let frames = sent.iter().flat_map(|packet| {
        let frame = Frame::ui("N0CALL", "SSDV", &[], packet).unwrap();
        kiss::encode(0, kiss::DATA, &frame.encode())
    });
    fs::write(path("frames.kiss"), frames.collect::<Vec<u8>>()).unwrap();

    let out = run(&["ssdv", &path("bytes"), &path("")]);
    assert!(out.status.success(), "{out:?}");
    let last = format!("160 by 128, {} packets, 1 missing\n", sent.len());
    assert!(String::from_utf8(out.stdout).unwrap().ends_with(&last));
    let first = fs::read(path("ssdv-N0CALL-7.jpg")).unwrap();
    assert!(first.starts_with(&[0xFF, 0xD8]));

    fs::write(path("ssdv-N0CALL-7.jpg"), "kept").unwrap();
    let out = run(&["packet", &path("frames.kiss"), "--pictures", &path("")]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(fs::read(path("ssdv-N0CALL-7.jpg")).unwrap(), b"kept");
    assert_eq!(fs::read(path("ssdv-N0CALL-7-2.jpg")).unwrap(), first);

    let out = run(&["ssdv", &path("ssdv-N0CALL-7.jpg"), &path("")]);
    assert!(String::from_utf8(out.stderr).unwrap().contains("no SSDV"));
    fs::remove_dir_all(&dir).unwrap();
}
