//! Receiving from a KiwiSDR, with a made-up one on this computer. Nobody's
//! receiver is ever asked.

use std::time::{Duration, Instant};

use fathom_receivers::kiwi::Visitor;
use fathom_receivers::made_up::{answers, lines, serve, tuned, Kiwi, KIWI};
use fathom_receivers::{Iq, KiwiSource, LiveRead, LiveSource, Native};

const NOBODY: Visitor<'_> = Visitor {
    name: "FathomTest",
    password_in: "FATHOM_TEST_NO_PASSWORD",
};

/// `count` samples that follow on each other, and how often some were lost
/// before them.
fn listen(source: &mut KiwiSource, count: usize) -> Result<(Vec<Iq>, usize), String> {
    let (mut all, mut lost) = (Vec::new(), 0);
    let mut buf = [[0.0; 2]; 512];
    let until = Instant::now() + Duration::from_secs(20);
    while all.len() < count {
        assert!(Instant::now() < until, "too slow");
        match source.read(&mut buf, Duration::from_millis(100))? {
            LiveRead::Samples(n) => all.extend_from_slice(&buf[..n]),
            LiveRead::Nothing => {}
            LiveRead::Lost => {
                all.clear();
                lost += 1;
            }
        }
    }
    Ok((all, lost))
}

/// The one strong tone in `samples`, Hz from the centre.
fn pitch(samples: &[Iq], rate: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for pair in samples.windows(2) {
        let [a, b] = pair[1].map(f64::from);
        let [c, d] = pair[0].map(f64::from);
        re += a * c + b * d;
        im += b * c - a * d;
    }
    f64::atan2(im, re) * rate / std::f64::consts::TAU
}

#[test]
fn a_tone_is_where_it_belongs_also_after_a_move() {
    let (addr, told) = serve(KIWI);
    let mut source = KiwiSource::open(&addr.to_string(), &NOBODY).unwrap();
    source.start(7_100_000.0, Some(40.0)).unwrap();
    assert_eq!(source.native(), Native::I16);
    let rate = source.sample_rate();
    assert_eq!(rate, 12_000.0);
    let (heard, lost) = listen(&mut source, 6_000).unwrap();
    assert!((pitch(&heard, rate) - 2_000.0).abs() < 1.0);
    source.tune(14_049_000.0).unwrap();
    let (heard, again) = listen(&mut source, 6_000).unwrap();
    assert!((pitch(&heard, rate) - 1_000.0).abs() < 1.0);
    assert_eq!(lost + again, 0);
    assert!(source.tune(31e6).is_err());
    assert!(source.set_gain(Some(130.0)).is_err());
    drop(source);
    let told = (tuned(&told), lines(&told));
    assert_eq!(told.0, ["7100.000", "14049.000"]);
    assert!(told.1[0].ends_with("/SND FathomTest"), "{told:?}");
    assert!(told.1.contains(&"SET ident_user=FathomTest".into()));
    assert_eq!(told.1.last().unwrap(), "closed");
}

#[test]
fn losses_an_overload_and_the_end_are_told() {
    let (addr, _) = serve(Kiwi {
        packets: 60,
        lost: 20,
        overloaded: 30,
        ..KIWI
    });
    let mut source = KiwiSource::open(&addr.to_string(), &NOBODY).unwrap();
    source.start(7_100_000.0, None).unwrap();
    let (_, lost) = listen(&mut source, 15_000).unwrap();
    assert_eq!(lost, 1);
    assert!(source.overloaded());
    assert!(!source.overloaded());
    let why = listen(&mut source, 40_000).unwrap_err();
    assert!(why.contains("ended the connection"), "{why}");
}

#[test]
fn one_that_does_not_let_us_in_says_why() {
    let refuses = |refusal| serve(Kiwi { refusal, ..KIWI }).0.to_string();
    let locked = serve(Kiwi {
        password: "x",
        ..KIWI
    });
    for (addr, why) in [
        (refuses("too_busy=4"), "is full"),
        (refuses("down"), "switched off by its owner"),
        (locked.0.to_string(), "Put it in FATHOM_TEST_NO_PASSWORD"),
        (
            answers("HTTP/1.1 200 OK".into()).to_string(),
            "is not a KiwiSDR",
        ),
        ("a b".into(), "HOST or HOST:PORT"),
    ] {
        let said = KiwiSource::open(&addr, &NOBODY).err().unwrap();
        assert!(said.contains(why), "{said}");
    }
}
