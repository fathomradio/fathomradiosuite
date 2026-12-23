//! Reports checked against the examples of the APRS Protocol Reference 1.2,
//! draft c (November 2024). Calls are made up.

use fathomdigital_modes::packet::stations::{Stations, What, MAX_STATIONS, MAX_TRACK};
use fathomdigital_modes::packet::{
    describe, parse_frame, Aprs, Frame, Position, Receiver, Report, Weather,
};

fn read(info: &str) -> Aprs {
    parse_frame("APZ001", info.as_bytes()).unwrap_or_else(|e| panic!("{info}: {e}"))
}

fn position(info: &str) -> Position {
    read(info).position().unwrap().clone()
}

fn weather(info: &str) -> Weather {
    position(info).extra.weather.unwrap()
}

fn near(value: Option<f64>, want: f64, within: f64) {
    let value = value.unwrap();
    assert!((value - want).abs() < within, "{value} is not {want}");
}

/// A report as the receiver gives it, heard from `source` at `at_ms`.
fn heard(rx: &mut Receiver, source: &str, info: &str, at_ms: i64) -> Report {
    let frame = Frame::ui(source, "APZ001", &[], info.as_bytes()).unwrap();
    rx.frame(0, &frame.encode(), at_ms).unwrap()
}

#[test]
fn course_speed_range_and_altitude() {
    let p = position("!4903.50N/07201.75W>088/036/A=001234 on the road");
    assert_eq!(p.extra.course_deg, Some(88));
    assert_eq!(p.extra.speed_knots, Some(36.0));
    near(p.extra.altitude_m, 376.12, 0.01);
    assert_eq!(p.comment, "on the road");
    near(
        position("!4903.50N/07201.75W>/A=-00100").extra.altitude_m,
        -30.48,
        0.01,
    );
    // PHG5132: 25 W, 20 ft, 3 dB is 7.9 miles by the formula of chapter 7.
    let p = position("!4903.50N/07201.75W#PHG5132 hill");
    near(p.extra.range_km, 12.7, 0.1);
    assert_eq!(p.comment, "hill");
    near(
        position("!4903.50N/07201.75W#RNG0050").extra.range_km,
        80.47,
        0.01,
    );
    // Not known is not zero.
    for unknown in ["000/000", ".../...", "   /   "] {
        let p = position(&format!("!4903.50N/07201.75W>{unknown}"));
        assert_eq!(
            (p.extra.course_deg, p.extra.speed_knots),
            (None, None),
            "{unknown}"
        );
        assert_eq!(p.comment, "");
    }
    // A comment that only looks like one stays a comment.
    let p = position("!4903.50N/07201.75W>400/036");
    assert_eq!((p.extra.course_deg, p.comment.as_str()), (None, "400/036"));
}

#[test]
fn compressed_course_range_and_altitude() {
    let p = position("=/5L!!<*e7>7P[");
    assert!((p.lat - 49.5).abs() < 1e-4 && (p.lon + 72.75).abs() < 1e-4);
    assert_eq!(p.extra.course_deg, Some(88));
    near(p.extra.speed_knots, 36.2, 0.05);
    near(
        position("=/5L!!<*e7>{?!").extra.range_km,
        20.13 * 1.609_344,
        0.05,
    );
    near(
        position("=/5L!!<*e7OS]S").extra.altitude_m,
        10_004.0 * 0.3048,
        1.0,
    );
    let p = position("=/5L!!<*e7> sTwith nothing");
    assert_eq!((p.extra.course_deg, p.extra.range_km), (None, None));
}

#[test]
fn a_mic_e_altitude_is_metres_and_leaves_the_comment() {
    let aprs = parse_frame("TQ3T5P", b"`dIgoZb>/\"4T}mobile").unwrap();
    let p = aprs.position().unwrap();
    near(p.extra.altitude_m, 61.0, 0.01);
    assert_eq!(p.comment, "mobile");
    assert_eq!(p.extra.course_deg, Some(270));
    // After a type byte.
    let aprs = parse_frame("TQ3T5P", b"`dIgoZb>/]\"4T}").unwrap();
    near(aprs.position().unwrap().extra.altitude_m, 61.0, 0.01);
}

#[test]
fn added_digits_make_a_position_more_precise() {
    let plain = position("!4130.00N/07300.00W>");
    let p = position("!4130.00N/07300.00W>here !W23!");
    assert!((p.lat - plain.lat - 0.002 / 60.0).abs() < 1e-9);
    assert!(
        (plain.lon - p.lon - 0.003 / 60.0).abs() < 1e-9,
        "west grows west"
    );
    assert_eq!((p.precision_m, p.comment.as_str()), (0.926, "here"));
    // !wAb!: 32 and 65 of 91, which the reference scales by 1.1.
    let p = position("!4130.00N/07300.00W>!wAb!");
    assert!((p.lat - plain.lat - 0.00352 / 60.0).abs() < 1e-9);
    assert!((plain.lon - p.lon - 0.00715 / 60.0).abs() < 1e-9);
    // Another datum is not mixed in.
    let p = position("!4130.00N/07300.00W>!N23!");
    assert_eq!((p.lat, p.comment.as_str()), (plain.lat, "!N23!"));
}

#[test]
fn objects_and_items_have_a_name_and_a_life() {
    let Aprs::Object(o) = read(";LEADER   *092345z4903.50N/07201.75W>088/036") else {
        panic!()
    };
    assert_eq!((o.name.as_str(), o.live), ("LEADER", true));
    assert_eq!(o.position.timestamp.as_deref(), Some("092345z"));
    assert_eq!(o.position.extra.course_deg, Some(88));
    let Aprs::Object(o) = read(";LEADER   _092345z4903.50N/07201.75W>088/036") else {
        panic!()
    };
    assert!(!o.live);
    assert!(matches!(
        read(";LEADER   *092345z/5L!!<*e7>7P["),
        Aprs::Object(_)
    ));
    let Aprs::Item(i) = read(")AID #2!4903.50N/07201.75WA") else {
        panic!()
    };
    assert_eq!((i.name.as_str(), i.live), ("AID #2", true));
    let Aprs::Item(i) = read(")AID#2_4903.50N/07201.75WA") else {
        panic!()
    };
    assert!(!i.live);
    assert!(matches!(read(")MOBIL!\\5L!!<*e79 sT"), Aprs::Item(_)));
    for bad in [
        ";SHORT*",
        ";LEADER   ?092345z4903.50N/07201.75W>",
        ";         *092345z4903.50N/07201.75W>",
        ")NO!4903.50N/07201.75WA",
        ")ELEVENCHARS!4903.50N/07201.75WA",
        ")NOTHING",
    ] {
        assert!(parse_frame("APZ001", bad.as_bytes()).is_err(), "{bad}");
    }
    // The shape of an area is not a course.
    let p = position(";SEARCH   *092345z4903.50N\\07201.75Wl110/310");
    assert_eq!((p.extra.course_deg, p.comment.as_str()), (None, "110/310"));
}

#[test]
fn weather_with_a_position() {
    let w = weather("!4903.50N/07201.75W_220/004g005t077r000p001P002h50b09900wRSW");
    assert_eq!(w.wind_from_deg, Some(220));
    near(w.wind_ms, 2.058, 0.001);
    near(w.gust_ms, 2.235, 0.001);
    near(w.temperature_c, 25.0, 0.001);
    assert_eq!(w.rain_hour_mm, Some(0.0));
    near(w.rain_day_mm, 0.254, 1e-9);
    near(w.rain_since_midnight_mm, 0.508, 1e-9);
    assert_eq!(w.humidity_percent, Some(50));
    assert_eq!(w.pressure_hpa, Some(990.0));
    assert_eq!(w.equipment, "wRSW");
    // Below zero, saturated air, calm, and a barometer that has nothing to say.
    let w = weather("@092345z4903.50N/07201.75W_000/000g...t-07h00b.....");
    near(w.temperature_c, -21.67, 0.01);
    assert_eq!((w.wind_ms, w.wind_from_deg), (Some(0.0), None));
    assert_eq!(
        (w.gust_ms, w.humidity_percent, w.pressure_hpa),
        (None, Some(100), None)
    );
    // Compressed, and as an object.
    let w = weather("=/5L!!<*e7_7P[g005t077r000p000P000h50b09900wRSW");
    assert_eq!(w.wind_from_deg, Some(88));
    near(w.wind_ms, 18.6, 0.05);
    assert!(weather(";BRENDA   *4903.50N/07201.75W_220/004g005b09900")
        .pressure_hpa
        .is_some());
    // Snow and sunlight.
    let w = weather("!4903.50N/07201.75W_220/004t020s1.5l234#1234");
    near(w.snow_day_mm, 38.1, 0.001);
    assert_eq!((w.sunlight_wm2, w.equipment.as_str()), (Some(1234), ""));
    // A weather symbol alone does not make a report.
    let p = position("!4903.50N/07201.75W_shack");
    assert_eq!((p.extra.weather, p.comment.as_str()), (None, "shack"));
}

#[test]
fn weather_without_a_position() {
    let Aprs::Weather { time, weather: w } =
        read("_10090556c220s004g005t077r000p000P000h50b09900wRSW")
    else {
        panic!()
    };
    assert_eq!((time.as_str(), w.wind_from_deg), ("10090556", Some(220)));
    // Miles an hour here, knots with a position.
    near(w.wind_ms, 1.788, 0.001);
    let Aprs::Weather { weather: w, .. } = read("_10090556c...s...g...t...P012Jim") else {
        panic!()
    };
    assert_eq!((w.wind_ms, w.temperature_c), (None, None));
    near(w.rain_since_midnight_mm, 3.048, 1e-9);
    assert!(parse_frame("APZ001", b"_1009").is_err());
}

#[test]
fn telemetry_in_both_forms() {
    let Aprs::Telemetry(t) = read("T#005,199,000,255,073,123,01101001") else {
        panic!()
    };
    assert_eq!(t.sequence, "005");
    assert_eq!(t.analog, [199.0, 0.0, 255.0, 73.0, 123.0]);
    assert_eq!(
        t.digital,
        Some([false, true, true, false, true, false, false, true])
    );
    let Aprs::Telemetry(t) = read("T#MIC199,000,255,073,123,01101001") else {
        panic!()
    };
    assert_eq!((t.sequence.as_str(), t.analog[0]), ("MIC", 199.0));
    let Aprs::Telemetry(t) = read("T#151,45.7,2.3,190.0,91.0,-7.3,00001100") else {
        panic!()
    };
    assert_eq!(t.analog, [45.7, 2.3, 190.0, 91.0, -7.3]);
    for bad in ["T#005,1e3", "T#005,inf", "T#005"] {
        assert!(parse_frame("APZ001", bad.as_bytes()).is_err(), "{bad}");
    }
    let p = position("!4130.00N/07300.00W>solar|ss1122334455!\"|");
    let t = p.extra.telemetry.unwrap();
    assert_eq!((t.sequence.as_str(), p.comment.as_str()), ("7544", "solar"));
    assert_eq!(t.analog, [1472.0, 1564.0, 1656.0, 1748.0, 1840.0]);
    let mut first = [false; 8];
    first[0] = true;
    assert_eq!(t.digital, Some(first));
    let t = position("!4130.00N/07300.00W>|!!!!|")
        .extra
        .telemetry
        .unwrap();
    assert_eq!((t.sequence.as_str(), t.analog), ("0", vec![0.0]));
    assert!(position("!4130.00N/07300.00W>a|b|c")
        .extra
        .telemetry
        .is_none());
}

#[test]
fn a_station_names_its_own_telemetry() {
    let mut rx = Receiver::new();
    let mut all = Stations::new();
    for (at, source, info) in [
        (1, "N0CALL-11", "T#005,199,000,255,073,123,01101001"),
        (
            2,
            "N0CALL-11",
            ":N0CALL-11:PARM.Battery,Btemp,ATemp,Pres,Alt,Camra,Chut,Sun,10m,ATV",
        ),
        (
            3,
            "N0CALL-11",
            ":N0CALL-11:UNIT.v/100,deg.F,deg.F,Mbar,Kft,Click,OPEN,on,on,hi",
        ),
        (
            4,
            "N0CALL-11",
            ":N0CALL-11:EQNS.0,5.2,0,0,.53,-32,3,4.39,49,-32,3,18,1,2,3",
        ),
        (5, "N0CALL-11", ":N0CALL-11:BITS.10110000,Test balloon"),
        // Someone else cannot rename them.
        (6, "K1ABC", ":N0CALL-11:PARM.Wrong"),
    ] {
        all.receive(&heard(&mut rx, source, info, at));
    }
    let station = all.get("N0CALL-11").unwrap();
    let readings = station.readings();
    assert_eq!(
        (readings[0].name.as_str(), readings[0].unit.as_str()),
        ("Battery", "v/100")
    );
    assert!((readings[0].value - 1034.8).abs() < 1e-9);
    assert!((readings[1].value + 32.0).abs() < 1e-9);
    let switches = station.switches();
    assert_eq!(switches.len(), 5, "only the named ones");
    assert_eq!(
        (switches[0].name.as_str(), switches[0].on),
        ("Camra", false)
    );
    assert_eq!((switches[2].name.as_str(), switches[2].on), ("Sun", true));
}

#[test]
fn a_gateway_passes_on_what_another_said() {
    let mut rx = Receiver::new();
    let mut all = Stations::new();
    let info = "}K1ABD>APZ001,TCPIP,K1ABC*:!4130.00N/07300.00W>far away";
    let report = heard(&mut rx, "K1ABC", info, 10);
    assert_eq!(report.said().unwrap().0, "K1ABD");
    assert!(describe(&report).contains("passed on from K1ABD: position 41.50000"));
    all.receive(&report);
    let station = all.get("K1ABD").unwrap();
    assert_eq!(station.gateway.as_deref(), Some("K1ABC"));
    assert!(
        all.get("K1ABC").is_none(),
        "the gateway said nothing of itself"
    );
    // Twice is one time too many, and it never runs away.
    let twice = read("}K1ABD>APZ001,TCPIP,K1ABC*:}N0CALL>APZ001,TCPIP,K1ABC*:>x");
    let Aprs::ThirdParty { report, .. } = twice else {
        panic!()
    };
    assert_eq!(
        *report,
        Aprs::NotDecoded {
            kind: "third-party"
        }
    );
    for bad in ["}", "}K1ABD", "}>APZ001:>x", "}TENLETTERS>APZ001:>x"] {
        assert!(parse_frame("APZ001", bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn the_list_keeps_the_latest_of_each() {
    let mut rx = Receiver::new();
    let mut all = Stations::new();
    all.receive(&heard(&mut rx, "K1ABC", "!4130.00N/07300.00W>one", 1_000));
    all.receive(&heard(&mut rx, "K1ABC", "!4130.00N/07300.00W>one", 2_000));
    all.receive(&heard(&mut rx, "K1ABC", ">on the air", 60_000));
    all.receive(&heard(&mut rx, "K1ABC", "!4131.00N/07300.00W>two", 120_000));
    // It no longer knows where it is: the last place stays, with its age.
    all.receive(&heard(&mut rx, "K1ABC", "!0000.00N\\00000.00W.", 180_000));
    let s = all.get("K1ABC").unwrap();
    assert_eq!(
        (s.reports, s.copies, s.last_heard_ms),
        (4, 1, 180_000),
        "a copy is not a report"
    );
    let (at, p) = s.position.as_ref().unwrap();
    assert_eq!((*at, p.comment.as_str()), (120_000, "two"));
    assert_eq!(s.track.len(), 1);
    assert_eq!(s.status.as_ref().unwrap().1, "on the air");

    let storm = ";BRENDA   *092345z4130.00N/07300.00W_220/004g005b09900";
    let key = all
        .receive(&heard(&mut rx, "K1ABC", storm, 200_000))
        .unwrap();
    let s = all.get(&key).unwrap();
    assert_eq!(
        (s.what, s.reported_by.as_deref()),
        (What::Object, Some("K1ABC"))
    );
    assert!(s.weather.is_some());
    assert_eq!(all.list()[0].0, key, "the newest first");
    // Another station takes over, then removes it.
    all.receive(&heard(&mut rx, "K1ABD", storm, 240_000));
    assert_eq!(all.get(&key).unwrap().reported_by.as_deref(), Some("K1ABD"));
    let gone = ";BRENDA   _092345z4130.00N/07300.00W_";
    assert_eq!(
        all.receive(&heard(&mut rx, "K1ABD", gone, 280_000)),
        Some(key.clone())
    );
    assert!(all.get(&key).is_none());
}

#[test]
fn the_way_of_a_report_names_who_repeated_it() {
    let mut rx = Receiver::new();
    let mut all = Stations::new();
    let mut frame = Frame::ui("K1ABC", "APZ001", &["N0CALL-3", "WIDE2-1"], b">on").unwrap();
    frame.digipeaters[0].flag = true;
    all.receive(&rx.frame(0, &frame.encode(), 1).unwrap());
    assert_eq!(all.get("K1ABC").unwrap().path, ["N0CALL-3*", "WIDE2-1"]);
}

#[test]
fn the_list_and_its_tracks_have_an_end() {
    let mut rx = Receiver::new();
    let mut all = Stations::new();
    for i in 0..MAX_STATIONS + 10 {
        all.receive(&heard(
            &mut rx,
            "K1ABC",
            &format!(")IT{i:05}!4130.00N/07300.00W>"),
            i as i64,
        ));
    }
    assert_eq!(all.list().len(), MAX_STATIONS);
    assert!(all.get("item:IT00000").is_none(), "the oldest made room");
    for i in 0..MAX_TRACK + 10 {
        let info = format!("!41{:02}.{:02}N/07300.00W>", i / 100, i % 100);
        all.receive(&heard(&mut rx, "K1ABD", &info, 1_000_000 + i as i64));
    }
    assert_eq!(all.get("K1ABD").unwrap().track.len(), MAX_TRACK);
}

/// Whatever comes off the air, reading it ends without a panic.
#[test]
fn damaged_reports_are_refused_quietly() {
    let good = [
        "!4903.50N/07201.75W_220/004g005t077r000p001P002h50b09900wRSW",
        "=/5L!!<*e7>7P[|ss1122334455!\"|/A=001234!wAb!",
        ";LEADER   *092345z4903.50N/07201.75W>088/036",
        ")AID#2!4903.50N/07201.75WAPHG5132",
        "T#005,199,000,255,073,123,01101001",
        "_10090556c220s004g005t077r000",
        "}K1ABD>APZ001,TCPIP,K1ABC*:!4130.00N/07300.00W>",
        "`dIgoZb>/\"4T}mobile",
    ];
    let mut seed = 1u32;
    for text in good {
        for end in 0..=text.len() {
            let _ = parse_frame("TQ3T5P", &text.as_bytes()[..end]);
        }
        for _ in 0..4000 {
            let mut bytes = text.as_bytes().to_vec();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % bytes.len();
                bytes[at] = (seed >> 24) as u8 & 0x7F;
            }
            if let Ok(aprs) = parse_frame("TQ3T5P", &bytes) {
                if let Some(p) = aprs.position() {
                    assert!(p.lat.abs() <= 90.01 && p.lon.abs() <= 180.01, "{bytes:?}");
                }
            }
        }
    }
}
