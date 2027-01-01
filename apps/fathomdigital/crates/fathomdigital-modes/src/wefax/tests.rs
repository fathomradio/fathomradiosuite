use super::*;

const RATE: SampleRate = SampleRate::HZ_8K;
const USUAL: Sending = Sending {
    density: Density::Ioc576,
    lpm: 120,
    half: false,
    narrow: false,
};

fn sent(sending: Sending, rows: usize, rate: SampleRate) -> (Chart, Vec<f32>) {
    let chart = test_chart(sending.density, rows);
    let mut pcm = vec![0.0; rate.hz() as usize];
    simulate(&chart, sending, rate, &mut pcm);
    (chart, pcm)
}

fn noise(pcm: &mut [f32], size: f32) {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    for sample in pcm {
        let mut sum = 0.0;
        for _ in 0..12 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            sum += (x >> 11) as f32 / (1u64 << 53) as f32 - 0.5;
        }
        *sample += size * sum;
    }
}

#[derive(Debug)]
struct Got {
    density: Density,
    lpm: u32,
    ppm: f64,
    off_hz: f64,
    width: usize,
    gray: Vec<u8>,
    end: Option<End>,
}

fn read(pcm: &[f32], rate: SampleRate) -> Vec<Got> {
    let mut receiver = FaxReceiver::new();
    let mut events = Vec::new();
    for part in pcm.chunks(1_111) {
        receiver.push(part, rate, &mut events).unwrap();
    }
    receiver.reset(&mut events);
    collect(events)
}

fn collect(events: Vec<FaxEvent>) -> Vec<Got> {
    let mut all: Vec<Got> = Vec::new();
    for event in events {
        match event {
            FaxEvent::Waiting => {}
            FaxEvent::Started {
                density,
                lpm,
                clock_ppm,
                off_hz,
                ..
            } => all.push(Got {
                density,
                lpm,
                ppm: clock_ppm,
                off_hz,
                width: density.width(),
                gray: Vec::new(),
                end: None,
            }),
            FaxEvent::Rows { first, gray, .. } => {
                let got = all.last_mut().unwrap();
                assert_eq!((first * got.width, gray.len()), (got.gray.len(), got.width));
                got.gray.extend(gray);
            }
            FaxEvent::Done { rows, end, .. } => {
                let got = all.last_mut().unwrap();
                got.gray.truncate(rows * got.width);
                got.end = Some(end);
            }
        }
    }
    all
}

/// Mean difference of the rows both have, each point being the mean of a few
/// around it so that a shift by a part of a point counts little.
fn error(got: &Got, chart: &Chart) -> f64 {
    let soft = |gray: &[u8], n: usize| {
        let from = n.saturating_sub(3);
        let part = &gray[from..(n + 4).min(gray.len())];
        part.iter().map(|v| f64::from(*v)).sum::<f64>() / part.len() as f64
    };
    let count = got.gray.len().min(chart.gray.len());
    (0..count)
        .map(|n| (soft(&got.gray, n) - soft(&chart.gray, n)).abs())
        .sum::<f64>()
        / count as f64
}

#[test]
fn every_kind_of_chart_is_painted() {
    for (ioc, lpm, half, hz) in [
        (576, 120, false, 8_000),
        (576, 120, true, 12_000),
        (288, 120, false, 44_100),
        (576, 60, false, 8_000),
        (288, 90, true, 48_000),
        (288, 240, false, 8_000),
        (576, 240, false, 12_000),
    ] {
        let sending = Sending {
            density: Density::of(ioc).unwrap(),
            lpm,
            half,
            narrow: false,
        };
        let rate = SampleRate::new(hz).unwrap();
        let rows = 90;
        let (chart, pcm) = sent(sending, rows, rate);
        let all = read(&pcm, rate);
        assert_eq!(all.len(), 1, "{sending:?}");
        let got = &all[0];
        assert_eq!((got.density, got.lpm), (sending.density, lpm));
        assert_eq!(got.end, Some(End::Stop));
        let count = got.gray.len() / got.width;
        assert!(count.abs_diff(rows) <= 1, "{sending:?}: {count} rows");
        let error = error(got, &chart);
        println!(
            "{ioc}/{lpm} {half}: {count} rows, {error:.1}, {:.1} ppm, {:.1} Hz",
            got.ppm, got.off_hz
        );
        assert!(error < 4.0, "{sending:?}: {error}");
        assert!(got.ppm.abs() < 15.0 && got.off_hz.abs() < 5.0, "{got:.0?}");
    }
}

#[test]
fn long_wave_charts_are_painted_also_from_a_recorder_with_a_wrong_clock() {
    let narrow = Sending {
        narrow: true,
        ..USUAL
    };
    let (chart, pcm) = sent(narrow, 300, RATE);
    // A recording of a real one was off by 1,800 ppm.
    for off in [0.0, 1.8e-3] {
        let mut pcm: Vec<f32> = (0..(pcm.len() as f64 / (1.0 + off)) as usize - 1)
            .map(|n| {
                let at = n as f64 * (1.0 + off);
                let (n, part) = (at as usize, at.fract() as f32);
                pcm[n] + part * (pcm[n + 1] - pcm[n])
            })
            .collect();
        noise(&mut pcm, 0.02);
        let all = read(&pcm, RATE);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].end, Some(End::Stop));
        let error = error(&all[0], &chart);
        println!("{off}: {error:.1}, {:.0} ppm", all[0].ppm);
        assert!(error < 10.0, "{off}: {error}");
        assert!((all[0].ppm - off * 1e6).abs() < 20.0, "{}", all[0].ppm);
    }
}

#[test]
fn a_wrong_clock_and_a_radio_off_tune_make_no_slant() {
    // 300 ppm, by a rate that is a little off.
    let (chart, pcm) = sent(USUAL, 600, RATE);
    let pcm: Vec<f32> = (0..(pcm.len() as f64 / 1.0003) as usize - 1)
        .map(|n| {
            let at = n as f64 * 1.0003;
            let (n, part) = (at as usize, at.fract() as f32);
            pcm[n] + part * (pcm[n + 1] - pcm[n])
        })
        .collect();
    let all = read(&pcm, RATE);
    assert_eq!(all.len(), 1);
    println!(
        "slant: {:.1} ppm, {:.1}, {} rows",
        all[0].ppm,
        error(&all[0], &chart),
        all[0].gray.len() / 1_810
    );
    assert!((all[0].ppm - 300.0).abs() < 15.0, "{}", all[0].ppm);
    let error = error(&all[0], &chart);
    assert!(error < 6.0, "{error}");
    // 150 Hz too high.
    let (chart, pcm) = sent(USUAL, 90, RATE);
    let len = pcm.len().next_power_of_two();
    let mut plans = fathomdigital_dsp::Transforms::default();
    let mut values = vec![Complex32::default(); len];
    values.iter_mut().zip(&pcm).for_each(|(v, s)| v.re = *s);
    plans.plan(len, false).run(&mut values);
    values[len / 2..].fill(Complex32::default());
    plans.plan(len, true).run(&mut values);
    let high: Vec<f32> = values[..pcm.len()]
        .iter()
        .enumerate()
        .map(|(n, v)| {
            let turn = TAU * 150.0 * n as f64 / 8_000.0;
            2.0 * (v * Complex32::new(turn.cos() as f32, turn.sin() as f32)).re / len as f32
        })
        .collect();
    let all = read(&high, RATE);
    assert_eq!(all.len(), 1);
    assert!((all[0].off_hz - 150.0).abs() < 5.0, "{}", all[0].off_hz);
    let error = self::error(&all[0], &chart);
    assert!(error < 4.0, "{error}");
}

#[test]
fn noise_and_a_fade_do_not_end_a_chart() {
    let (chart, mut pcm) = sent(USUAL, 300, RATE);
    // Nothing for 20 s in its middle.
    pcm[8_000 * 90..8_000 * 110].fill(0.0);
    noise(&mut pcm, 0.18);
    let all = read(&pcm, RATE);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].end, Some(End::Stop));
    let count = all[0].gray.len() / all[0].width;
    assert!(count.abs_diff(300) <= 1, "{count}");
    // The last rows are still in place.
    let tail = 230 * 1_810..290 * 1_810;
    let error = error(
        &Got {
            gray: all[0].gray[tail.clone()].to_vec(),
            width: 1_810,
            ..all[0]
        },
        &Chart {
            width: 1_810,
            gray: chart.gray[tail].to_vec(),
        },
    );
    println!("in noise: {error:.1}, {:.0} ppm", all[0].ppm);
    assert!(error < 40.0, "{error}");
}

#[test]
fn charts_follow_each_other_and_a_lost_stop_tone_does_no_harm() {
    let (_, one) = sent(USUAL, 60, RATE);
    let sending = Sending {
        density: Density::Ioc288,
        ..USUAL
    };
    let (_, two) = sent(sending, 60, RATE);
    let mut pcm = one[..one.len() - 8_000 * 15].to_vec();
    pcm.extend(&two[8_000..]);
    pcm.extend(&one);
    let all = read(&pcm, RATE);
    let ends: Vec<_> = all.iter().map(|g| (g.density.ioc(), g.end)).collect();
    assert_eq!(
        ends,
        [
            (576, Some(End::Next)),
            (288, Some(End::Stop)),
            (576, Some(End::Stop))
        ]
    );
    for got in &all {
        assert!((got.gray.len() / got.width).abs_diff(60) <= 1);
    }
}

#[test]
fn a_chart_can_be_started_and_ended_in_its_middle() {
    let (_, pcm) = sent(USUAL, 120, RATE);
    let mut receiver = FaxReceiver::new();
    let mut events = Vec::new();
    assert!(!receiver.start(Density::Ioc576, 120, &mut events));
    receiver.push(&vec![0.0; 800], RATE, &mut events).unwrap();
    assert!(receiver.start(Density::Ioc576, 120, &mut events));
    assert!(!receiver.start(Density::Ioc576, 100, &mut events));
    // From 10 s after its first line.
    let from = 8_000 * 46;
    receiver
        .push(&pcm[from..from + 8_000 * 20 + 80], RATE, &mut events)
        .unwrap();
    assert!(receiver.is_painting());
    receiver.stop(&mut events);
    let all = collect(events);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].end, Some(End::Asked));
    assert_eq!(all[0].gray.len() / all[0].width, 40);
}

#[test]
fn nothing_is_painted_from_other_signals() {
    let seconds = 60;
    let mut other = vec![0.0f32; 8_000 * seconds];
    noise(&mut other, 0.3);
    let steady = |hz: f64| -> Vec<f32> {
        (0..8_000 * seconds)
            .map(|n| (TAU * hz * n as f64 / 8_000.0).sin() as f32 * 0.5)
            .collect()
    };
    // Keyed on and off, 5 times a second.
    let mut keyed = steady(1_800.0);
    for part in keyed.chunks_mut(1_600) {
        part[800..].fill(0.0);
    }
    noise(&mut keyed, 0.05);
    let mut shifted: Vec<f32> = Vec::new();
    let mut phase = 0.0f64;
    let mut x = 1u32;
    for n in 0..8_000 * seconds {
        // 45 baud, at random.
        if n % 176 == 0 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        }
        let hz = if x >> 31 == 1 { 2_125.0 } else { 2_295.0 };
        phase += TAU * hz / 8_000.0;
        shifted.push(0.5 * phase.sin() as f32);
    }
    for (name, pcm) in [
        ("noise", other),
        ("silence", vec![0.0; 8_000 * seconds]),
        ("black", steady(1_500.0)),
        ("white", steady(2_300.0)),
        ("keyed", keyed),
        ("shifted", shifted),
    ] {
        let all = read(&pcm, RATE);
        assert!(all.is_empty(), "{name}: {}", all.len());
    }
}
