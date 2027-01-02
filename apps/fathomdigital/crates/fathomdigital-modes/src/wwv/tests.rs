use super::*;

const RATE: SampleRate = SampleRate::HZ_8K;
/// 23:55:20 UTC on 31 December 2028, a leap year.
const LATE: i64 = 1_861_919_720;

fn noise(pcm: &mut [f32], size: f32, seed: u64) {
    let mut x = seed;
    for sample in pcm {
        let mut sum = 0.0;
        for _ in 0..6 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            sum += (x >> 11) as f32 / (1u64 << 53) as f32 - 0.5;
        }
        *sample += size * sum * std::f32::consts::SQRT_2;
    }
}

/// Each second with the time in the audio at which it began.
fn read(pcm: &[f32], rate: SampleRate) -> (Vec<(f64, Second)>, usize) {
    let mut receiver = TimeReceiver::new();
    let (mut seconds, mut none, mut end) = (Vec::new(), 0, 0);
    for part in pcm.chunks(997) {
        let mut events = Vec::new();
        receiver.push(part, rate, &mut events).unwrap();
        end += part.len();
        for event in events {
            match event {
                TimeEvent::Second(s) => {
                    seconds.push((end as f64 / f64::from(rate.hz()) - s.ago_s, s));
                }
                TimeEvent::NoTicks => none += 1,
            }
        }
    }
    (seconds, none)
}

fn sent(station: Station, utc: i64, seconds: usize, notes: Notes, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    simulate(station, utc, seconds, notes, rate, &mut pcm);
    pcm
}

/// The first second with a time. Every time has to be right, for audio that
/// begins at `utc`.
fn check(seconds: &[(f64, Second)], utc: i64, speed: f64) -> Option<usize> {
    // The ticks are averaged over some seconds, in which a wrong clock moves.
    let within = if speed == 1.0 { 3.0 } else { 6.0 };
    for (at, second) in seconds {
        if let Lock::Time { utc_ms, .. } = second.lock {
            let want = 1_000.0 * (utc as f64 + at * speed);
            assert!((utc_ms as f64 - want).abs() < within, "{utc_ms} for {want}");
        }
    }
    seconds
        .iter()
        .position(|(_, s)| matches!(s.lock, Lock::Time { .. }))
}

#[test]
fn the_example_of_the_publication_is_made() {
    // Figure 2.7: 2001, day 173, 21:10, UT1 0.3 s ahead.
    let notes = Notes {
        ut1_tenths: 3,
        summer: true,
        leap: false,
    };
    let utc = (days_before(2001) + 172) * 86_400 + 21 * 3_600 + 600;
    assert_eq!(utc, 993_244_200);
    let ones: Vec<usize> = (0..60).filter(|n| frame(utc, notes)[*n] == 500).collect();
    let year = [4, 50, 56, 57, 2, 55];
    let time = [15, 20, 26, 30, 31, 35, 36, 37, 40];
    let mut want: Vec<usize> = year.into_iter().chain(time).collect();
    want.sort_unstable();
    assert_eq!(ones, want);
}

#[test]
fn both_stations_are_read_at_every_rate() {
    let notes = Notes {
        ut1_tenths: -2,
        summer: true,
        leap: true,
    };
    for (station, hz) in [
        (Station::Wwv, 8_000),
        (Station::Wwvh, 12_000),
        (Station::Wwv, 44_100),
        (Station::Wwvh, 48_000),
    ] {
        let rate = SampleRate::new(hz).unwrap();
        let utc = 1_800_000_013;
        let mut pcm = vec![0.0; hz as usize * 37 / 100];
        pcm.extend(sent(station, utc, 150, notes, rate));
        noise(&mut pcm, 0.05, 7);
        let (seconds, none) = read(&pcm, rate);
        assert_eq!(none, 0);
        let shifted: Vec<_> = seconds.iter().map(|(at, s)| (at - 0.37, *s)).collect();
        let first = check(&shifted, utc, 1.0).expect("no time");
        // It begins at 13 s, so the first whole minute ends after 107 s.
        assert!(first < 115, "{first}");
        let last = seconds.last().unwrap().1;
        assert_eq!((last.station, last.notes), (station, Some(notes)));
        assert!(last.tick_db > 15.0 && last.other_db.is_none(), "{last:?}");
        assert!(matches!(last.lock, Lock::Time { held: false, .. }));
    }
}

#[test]
fn a_new_year_after_a_leap_year_is_counted_right() {
    let mut pcm = sent(Station::Wwv, LATE, 600, Notes::default(), RATE);
    noise(&mut pcm, 0.2, 3);
    let (seconds, _) = read(&pcm, RATE);
    assert!(check(&seconds, LATE, 1.0).is_some_and(|n| n < 170));
    let held = |s: &Second| matches!(s.lock, Lock::Time { held: true, .. });
    assert!(!held(&seconds.last().unwrap().1));
}

#[test]
fn a_fast_sound_card_does_not_matter() {
    // 100 ppm, by a rate that is a little off.
    let made = SampleRate::new(50_005).unwrap();
    let pcm = sent(Station::Wwv, 1_800_000_000, 400, Notes::default(), made);
    let (seconds, _) = read(&pcm, SampleRate::new(50_000).unwrap());
    assert!(check(&seconds, 1_800_000_000, 1.0 / 1.0001).is_some());
    assert!(matches!(
        seconds.last().unwrap().1.lock,
        Lock::Time { held: false, .. }
    ));
}

#[test]
fn nothing_is_read_from_noise_and_other_signals() {
    let mut quiet = vec![0.0; 8_000 * 120];
    let (seconds, none) = read(&quiet, RATE);
    assert_eq!((seconds.len(), none), (0, 1));
    noise(&mut quiet, 0.3, 11);
    let (seconds, none) = read(&quiet, RATE);
    assert_eq!((seconds.len(), none), (0, 1));
    // Ticks without a code, like a clock beside a microphone.
    let mut clock = vec![0.0; 8_000 * 300];
    for second in clock.chunks_mut(8_000) {
        for (n, s) in second[..40].iter_mut().enumerate() {
            *s = (TAU * n as f64 / 8.0).sin() as f32;
        }
    }
    noise(&mut clock, 0.1, 5);
    let (seconds, _) = read(&clock, RATE);
    assert!(seconds.len() > 250);
    assert!(seconds.iter().all(|(_, s)| s.lock == Lock::Seconds));
}

#[test]
fn ticks_that_end_are_reported() {
    let mut pcm = sent(Station::Wwv, 1_800_000_000, 90, Notes::default(), RATE);
    pcm.extend(vec![0.0; 8_000 * 120]);
    noise(&mut pcm, 0.1, 21);
    let (seconds, none) = read(&pcm, RATE);
    check(&seconds, 1_800_000_000, 1.0);
    assert_eq!(none, 1);
    assert!(seconds.len() < 180, "{}", seconds.len());
}

#[test]
#[ignore = "a measurement; run it with --release"]
fn how_weak_it_may_be() {
    for size in [0.1f32, 0.3, 0.6, 1.0, 1.5, 2.0, 3.0] {
        let mut line = String::new();
        for seed in 1..=8 {
            let mut pcm = sent(Station::Wwv, LATE - 3_000, 600, Notes::default(), RATE);
            noise(&mut pcm, size, 0x9e37_79b9 * seed);
            let (seconds, _) = read(&pcm, RATE);
            let first = check(&seconds, LATE - 3_000, 1.0);
            let db = seconds.last().map_or(0.0, |s| s.1.tick_db);
            line += &format!(" {}/{db:.0}dB", first.map_or("-".into(), |n| n.to_string()));
        }
        println!("noise {size}: {line}");
    }
}
