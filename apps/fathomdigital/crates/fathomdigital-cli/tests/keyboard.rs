//! `fathomdigital decode` and `encode` as an operator runs them.

use std::process::{Command, Output};

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fathomdigital-modes/tests/vectors/rtty-45.wav"
);

fn digital(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn the_golden_recording_prints_its_text() {
    let out = digital(&["decode", GOLDEN]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "CQ CQ DE N0CALL N0CALL FN31 K\n");
}

#[test]
fn an_encoded_file_reads_back_and_is_never_overwritten() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-rtty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("wide.wav");
    let file = file.to_str().unwrap();
    let how = [
        "--mode",
        "rtty-75",
        "--shift",
        "850",
        "--center",
        "1700",
        "--reverse",
    ];
    let made = digital(&[&["encode", file, "ryry de n0call"][..], &how].concat());
    assert!(made.status.success(), "{}", text(&made.stderr));
    let read = digital(&[&["decode", file][..], &how].concat());
    assert_eq!(text(&read.stdout), "RYRY DE N0CALL\n");

    let before = std::fs::read(file).unwrap();
    assert_eq!(digital(&["encode", file, "K"]).status.code(), Some(1));
    assert_eq!(std::fs::read(file).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tones_read_and_write_with_their_own_options() {
    for mode in [
        "dominoex-16",
        "thor-16",
        "mfsk16",
        "olivia-8-250",
        "mt63-1000-long",
    ] {
        let golden = GOLDEN.replace("rtty-45", mode);
        let out = digital(&["decode", &golden, "--mode", mode]);
        assert_eq!(text(&out.stdout), "CQ de N0CALL FN31\n", "{mode}");
        let out = digital(&["decode", &golden, "--mode", mode, "--shift", "170"]);
        assert_eq!(out.status.code(), Some(1));
    }
}

#[test]
fn psk_reads_and_writes_with_its_own_options() {
    let golden = GOLDEN.replace("rtty-45", "psk31");
    let out = digital(&["decode", &golden, "--mode", "psk31"]);
    assert_eq!(text(&out.stdout), "CQ CQ de N0CALL N0CALL FN31 pse k\n");
    let out = digital(&["decode", &golden, "--mode", "psk31", "--shift", "170"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("psk31 has no --shift"));

    let dir = std::env::temp_dir().join(format!("fathomdigital-psk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("q.wav");
    let file = file.to_str().unwrap();
    let how = ["--mode", "qpsk63", "--center", "1500", "--reverse"];
    let made = digital(&[&["encode", file, "de n0call"][..], &how].concat());
    assert!(made.status.success(), "{}", text(&made.stderr));
    let read = digital(&[&["decode", file][..], &how].concat());
    assert_eq!(text(&read.stdout), "de n0call\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ft8_and_ft4_print_a_line_for_each_message() {
    for (mode, level) in [("ft8", "1500 Hz"), ("ft4", "1500 Hz")] {
        let golden = GOLDEN.replace("rtty-45", mode);
        let out = digital(&["decode", &golden, "--mode", mode, "--depth", "fast"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let line = text(&out.stdout);
        let parts: Vec<&str> = line.trim_end().split('\t').collect();
        assert_eq!(parts.len(), 5, "{line}");
        assert_eq!((parts[0], parts[2]), ("00:00:00", "+0.0 s"));
        assert_eq!((parts[3], parts[4]), (level, "CQ N0CALL"));
        for bad in [
            &["--shift", "170"][..],
            &["--depth", "x"],
            &["--center", "9"],
        ] {
            let out = digital(&[&["decode", &golden, "--mode", mode][..], bad].concat());
            assert_eq!(out.status.code(), Some(1), "{bad:?}");
        }
    }
    let dir = std::env::temp_dir().join(format!("fathomdigital-ft-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ft4.wav");
    let file = file.to_str().unwrap();
    let how = ["--mode", "ft4", "--center", "800"];
    let made = digital(&[&["encode", file, "k1abc k1abd rr73"][..], &how].concat());
    assert!(made.status.success(), "{}", text(&made.stderr));
    let read = text(&digital(&["decode", file, "--mode", "ft4"]).stdout);
    assert!(read.ends_with("758 Hz\tK1ABC K1ABD RR73\n"), "{read}");
    std::fs::remove_dir_all(&dir).unwrap();
    let long = digital(&["encode", "never.wav", "THIS IS TOO LONG", "--mode", "ft8"]);
    assert_eq!(long.status.code(), Some(1));
    assert!(text(&long.stderr).contains("13 characters"));
}

#[test]
fn wspr_prints_a_line_for_each_message() {
    let golden = GOLDEN.replace("rtty-45", "wspr");
    let out = digital(&["decode", &golden, "--mode", "wspr"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let line = text(&out.stdout);
    let parts: Vec<&str> = line.trim_end().split('\t').collect();
    assert_eq!((parts[0], parts[2]), ("00:00:00", "+0.0 s"), "{line}");
    assert_eq!((parts[3], parts[5]), ("1498 Hz", "K1ABC FN31 37"));
    assert!(parts[4].ends_with(".0 Hz drift"), "{line}");
    let dir = std::env::temp_dir().join(format!("fathomdigital-wspr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("wspr.wav");
    let file = file.to_str().unwrap();
    let how = ["--mode", "wspr", "--center", "1580"];
    let made = digital(&[&["encode", file, "k1abd fn31 23"][..], &how].concat());
    assert!(made.status.success(), "{}", text(&made.stderr));
    let read = text(&digital(&["decode", file, "--mode", "wspr"]).stdout);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(read.contains("\t1578 Hz\t"), "{read}");
    assert!(read.ends_with(" Hz drift\tK1ABD FN31 23\n"), "{read}");
    for bad in [
        &["encode", "never.wav", "N0CALL FN31 37"][..],
        &["encode", "never.wav", "K1ABC FN31 37", "--center", "900"],
        &["decode", &golden, "--shift", "170"],
        &["send", "N0CALL FN31 37", "--output", "none"],
    ] {
        let out = digital(&[bad, &["--mode", "wspr"]].concat());
        assert_eq!(out.status.code(), Some(1), "{bad:?}");
    }
}

#[test]
fn jt_modes_print_a_line_for_each_message_and_are_not_sent() {
    for mode in ["jt65-a", "jt9-a", "jt4-a"] {
        let golden = GOLDEN.replace("rtty-45", mode);
        let line = text(&digital(&["decode", &golden, "--mode", mode]).stdout);
        assert!(line.starts_with("00:00:00\t"), "{line}");
        assert!(line.ends_with(" Hz\tCQ K1ABC FN31\n"), "{line}");
    }
    let dir = std::env::temp_dir().join(format!("fathomdigital-jt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("jt.wav");
    let file = file.to_str().unwrap();
    let how = ["--mode", "jt9-b", "--center", "2000"];
    let made = digital(&[&["encode", file, "tu 73 k1abd"][..], &how].concat());
    assert!(made.status.success(), "{}", text(&made.stderr));
    let read = text(&digital(&["decode", file, "--mode", "jt9-b"]).stdout);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(read.ends_with("1985 Hz\tTU 73 K1ABD\n"), "{read}");
    for bad in [
        &["encode", "never.wav", "K1ABC K1ABD FN31 AND MORE"][..],
        &["encode", "never.wav", "TU 73", "--center", "120"],
        &["send", "K1ABC K1ABD FN31 AND MORE", "--output", "none"],
        &[
            "send",
            "CQ K1ABC FN31",
            "--output",
            "none",
            "--max-tx-s",
            "30",
        ],
    ] {
        let out = digital(&[bad, &["--mode", "jt65-b"]].concat());
        assert_eq!(out.status.code(), Some(1), "{bad:?}");
    }
}

#[test]
fn a_mode_without_a_codec_says_so() {
    let out = digital(&["decode", GOLDEN, "--mode", "q65"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("q65 is not implemented"));
    assert_eq!(digital(&["decode"]).status.code(), Some(1));
    assert_eq!(
        digital(&["decode", GOLDEN, "--shift"]).status.code(),
        Some(1)
    );
}

#[test]
fn find_reports_each_signal_with_its_settings() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-find-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let sent = [
        (
            "a.wav",
            "rtty-45",
            "1000",
            "cq de n0call fn31\nwx is fair k",
        ),
        ("b.wav", "rtty-75", "2000", "n0call de n0call r r tu 73 sk"),
    ];
    let mut sum: Vec<i32> = Vec::new();
    for (name, mode, center, text) in sent {
        let made = digital(&[
            "encode",
            &file(name),
            text,
            "--mode",
            mode,
            "--center",
            center,
        ]);
        assert!(made.status.success());
        let mut wav = hound::WavReader::open(file(name)).unwrap();
        for (n, sample) in wav.samples::<i16>().enumerate() {
            if n == sum.len() {
                sum.push(0);
            }
            sum[n] += i32::from(sample.unwrap()) / 2;
        }
    }
    let spec = hound::WavReader::open(file("a.wav")).unwrap().spec();
    let mut both = hound::WavWriter::create(file("both.wav"), spec).unwrap();
    for sample in sum {
        both.write_sample(sample as i16).unwrap();
    }
    both.finalize().unwrap();

    let out = digital(&["decode", &file("both.wav"), "--find"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    let id = |mode: &str| {
        let found = |line: &&str| line.contains(&format!("\tfound\t{mode}, 170 Hz shift"));
        printed.lines().find(found).expect(mode)[..1].to_string()
    };
    let (slow, fast) = (id("rtty-45"), id("rtty-75"));
    for line in [
        format!("{slow}\tcq\tCQ DE N0CALL FN31\n"),
        format!("{slow}\ttext\tWX IS FAIR K\n"),
        format!("{fast}\ttext\tN0CALL DE N0CALL R R TU 73 SK\n"),
    ] {
        assert!(printed.contains(&line), "{line} in {printed}");
    }
    assert_eq!(printed.lines().count(), 5, "{printed}");

    let both = digital(&["decode", GOLDEN, "--find", "--shift", "170"]);
    assert_eq!(both.status.code(), Some(1));
    assert!(text(&both.stderr).contains("--shift"));
}

#[test]
fn find_psk_reads_every_golden_recording() {
    std::thread::scope(|scope| {
        for kind in ["psk", "qpsk"] {
            for baud in ["31", "63", "125", "250", "500"] {
                scope.spawn(move || {
                    let mode = format!("{kind}{baud}");
                    let file = GOLDEN.replace("rtty-45", &mode);
                    let out = digital(&["decode", &file, "--find", "psk"]);
                    assert!(out.status.success(), "{}", text(&out.stderr));
                    let printed = text(&out.stdout);
                    let lines: Vec<&str> = printed.lines().collect();
                    let [found, cq] = lines[..] else {
                        panic!("{mode}: {printed}");
                    };
                    let start = format!("1\tfound\t{mode}, 1000 Hz, ");
                    assert!(found.starts_with(&start), "{printed}");
                    assert!(found.ends_with(" dB"), "{printed}");
                    assert_eq!(cq, "1\tcq\tCQ CQ de N0CALL N0CALL FN31 pse k");
                });
            }
        }
    });
}

#[test]
fn find_tones_names_and_reads_each_kind() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-tones-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let said = "CQ CQ de N0CALL N0CALL FN31 pse k";
    for mode in ["dominoex-11", "thor-16", "mfsk16"] {
        let file = dir.join(mode).with_extension("wav");
        let file = file.to_string_lossy().into_owned();
        let how = ["--mode", mode, "--center", "1210"];
        let made = digital(&[&["encode", &file, said][..], &how].concat());
        assert!(made.status.success(), "{}", text(&made.stderr));
        let out = digital(&["decode", &file, "--find", "tones"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let printed = text(&out.stdout);
        let lines: Vec<&str> = printed.lines().collect();
        let [found, cq] = lines[..] else {
            panic!("{mode}: {printed}");
        };
        assert!(
            found.starts_with(&format!("1\tfound\t{mode}, 12")),
            "{found}"
        );
        assert_eq!(cq, format!("1\tcq\t{said}"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
    let turned = digital(&["decode", GOLDEN, "--reverse", "--find", "tones"]);
    assert!(turned.status.success(), "{}", text(&turned.stderr));
    let other = digital(&["decode", GOLDEN, "--reverse", "--find", "psk"]);
    assert_eq!(other.status.code(), Some(1));
}

#[test]
fn letters_are_drawn_and_made() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-hell-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for mode in ["hell", "hell-smt", "hell-cmt"] {
        let made = dir.join(format!("{mode}.wav"));
        let made = made.to_string_lossy().into_owned();
        let file = GOLDEN.replace("rtty-45", mode);
        let out = digital(&["decode", &file, "--mode", mode]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let drawn = std::fs::read_to_string(file.replace(".wav", ".txt")).unwrap();
        // The recording is a little longer than a line.
        let line = |all: &str| all.lines().nth(2).unwrap().to_string();
        let first = line(&text(&out.stdout));
        assert!(!first.is_empty() && line(&drawn).starts_with(&first));

        let out = digital(&["encode", &made, "K1ABC de N0CALL", "--mode", mode]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let out = digital(&["encode", &made, "K", "--mode", mode, "--reverse"]);
        assert_eq!(out.status.code(), Some(1));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
