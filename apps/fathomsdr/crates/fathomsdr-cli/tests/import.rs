//! `import`, over a made-up WAV file.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(args)
        .output()
        .unwrap()
}

/// A tone 2 kHz above the centre, 48,000 samples/s, 16 bits, half a second.
fn wave(auxi: bool) -> Vec<u8> {
    let mut all = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    all.extend(48_000u32.to_le_bytes());
    all.extend(192_000u32.to_le_bytes());
    all.extend([4, 0, 16, 0]);
    if auxi {
        all.extend(b"auxi\x44\0\0\0");
        for part in [2026u16, 1, 5, 2, 3, 4, 5, 0, 2026, 1, 5, 2, 3, 4, 6, 0] {
            all.extend(part.to_le_bytes());
        }
        all.extend(7_100_000u32.to_le_bytes());
        all.extend([0; 32]);
    }
    all.extend(b"data");
    all.extend(96_000u32.to_le_bytes());
    for n in 0..24_000 {
        let phase = std::f64::consts::TAU * 2_000.0 * f64::from(n) / 48_000.0;
        for value in [phase.cos(), phase.sin()] {
            all.extend(((value * 8_000.0) as i16).to_le_bytes());
        }
    }
    all
}

#[test]
fn a_wav_recording_of_another_program_is_imported() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    let (tells, silent, meta) = (path("a.wav"), path("b.wav"), path("a.sigmf-meta"));
    std::fs::write(&tells, wave(true)).unwrap();
    std::fs::write(&silent, wave(false)).unwrap();

    let out = run(&["import", &tells, &meta]);
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{said}");
    assert!(said.contains("wrote 0.50 s | center 7100000 Hz"), "{said}");
    assert!(said.contains("2026-01-02T03:04:05Z"), "{said}");
    let data = std::fs::read(path("a.sigmf-data")).unwrap();
    assert_eq!(data, wave(true)[wave(true).len() - 96_000..]);

    // The tone is heard at its place, on the right side of the centre, and on
    // the other one with the channels exchanged.
    let swapped = path("swapped.sigmf-meta");
    assert!(run(&["import", &tells, &swapped, "--order", "qi"])
        .status
        .success());
    let loud = |from: &str, memory: &str| {
        let wav = format!("{from}-{}.wav", &memory[..7]);
        let out = run(&["audio", from, memory, &wav, "--fixed-level"]);
        assert!(out.status.success(), "{out:?}");
        let audio = std::fs::read(&wav).unwrap();
        let samples = audio[44..].as_chunks::<2>().0;
        samples
            .iter()
            .map(|s| i16::from_le_bytes(*s).unsigned_abs())
            .max()
            .unwrap()
    };
    for (from, heard, silent) in [
        (&meta, "7101000:3000:usb", "7097000:3000:usb"),
        (&swapped, "7097000:3000:usb", "7101000:3000:usb"),
    ] {
        let levels = (loud(from, heard), loud(from, silent));
        assert!(levels.0 > 100 * levels.1.max(1), "{from}: {levels:?}");
    }

    // Nothing is guessed and nothing is written over.
    for (args, why) in [
        (vec!["import", &silent, "b.sigmf-meta"], "--center HZ"),
        (vec!["import", &tells, &meta], "already there"),
        (vec!["import", &meta, "c.sigmf-meta"], "not a WAV"),
        (vec!["inspect", &tells], "fathomsdr import"),
    ] {
        let out = run(&args);
        let said = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(said.contains(why), "{said}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
