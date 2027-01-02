use super::*;
use axum::body::{to_bytes, Body};
use fathom_core::{render_audio, write_wav, Station};
use futures_util::StreamExt;
use tower::ServiceExt;

#[test]
fn upload_errors_are_bad_requests() {
    let response = ApiError("not a RIFF WAVE file".into()).into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn stdin_keeps_an_odd_byte_for_the_next_read() {
    let (samples, used) = pcm_s16le(&[0x00, 0x40, 0x01]);
    assert_eq!(used, 2);
    assert_eq!(samples.len(), 1);
    assert!((samples[0] - 0.5).abs() < 0.001, "{}", samples[0]);
}

#[test]
fn a_pcm_stream_is_not_labeled_idle() {
    let mut args = ServeSettings::defaults();
    args.raw_s16 = true;
    assert_eq!(live_source(&args), "stdin pcm");
    assert_eq!(
        capture_block_reason(&args),
        "This listener is reading stdin PCM."
    );
}

#[test]
fn a_sound_card_listener_can_change_devices() {
    let mut args = ServeSettings::defaults();
    args.audio = true;
    args.audio_device = Some("USB Audio CODEC".into());
    assert_eq!(capture_block_reason(&args), "");
    assert_eq!(live_source(&args), "audio input");
    args.rtl_tcp = Some("127.0.0.1:1234".into());
    args.audio = false;
    args.audio_device = None;
    assert_eq!(capture_block_reason(&args), "This listener is on rtl_tcp.");
}

#[test]
fn an_audio_fault_retries_instead_of_looking_like_silence() {
    assert_eq!(audio_step(CaptureEvent::Fault("unplugged".into())), "retry");
    assert_eq!(audio_step(CaptureEvent::Samples(vec![0.1])), "audio");
    assert_eq!(audio_step(CaptureEvent::Samples(Vec::new())), "skip");
}

#[test]
fn cat_retries_stay_quick_for_the_first_minute() {
    let secs = |s: u64| fathomcw_rig::retry_delay(Duration::from_secs(s));
    for s in [0, 1, 5, 20, 59] {
        assert_eq!(secs(s), Duration::from_secs(1), "{s} s in");
    }
    assert_eq!(secs(60), Duration::from_secs(2));
    assert_eq!(secs(90), Duration::from_secs(4));
    assert_eq!(secs(150), Duration::from_secs(16));
    assert_eq!(secs(180), Duration::from_secs(30));
    assert_eq!(secs(4000), Duration::from_secs(30));
}

#[test]
fn two_failures_a_second_still_retry_every_second() {
    // A read failure then a refused connect, ten times over: still the
    // first seconds of the outage.
    let mut outage = fathomcw_rig::Outage::default();
    for _ in 0..20 {
        assert_eq!(outage.fail(), Duration::from_secs(1));
    }
    outage.clear();
    assert_eq!(outage.delay(), Duration::from_secs(1));
}

#[test]
fn retry_backoff_caps_at_thirty_seconds() {
    assert_eq!(next_delay(Duration::from_secs(1)), Duration::from_secs(2));
    assert_eq!(next_delay(Duration::from_secs(16)), Duration::from_secs(30));
    assert_eq!(next_delay(Duration::from_secs(30)), Duration::from_secs(30));
}

/// A slow rigctld: every reply takes 15 ms, like a CI-V round trip.
fn slow_rigctld() -> (u16, Arc<parking_lot::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let sets = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = Arc::clone(&sets);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let seen = Arc::clone(&seen);
            std::thread::spawn(move || {
                let mut out = stream.try_clone().unwrap();
                let mut hz = 7_026_000u64;
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    std::thread::sleep(Duration::from_millis(15));
                    let line = line.trim().to_string();
                    let reply = if line == "f" {
                        format!("{hz}\n")
                    } else if line == "m" {
                        "CW\n500\n".to_string()
                    } else if let Some(value) = line.strip_prefix("F ") {
                        hz = value.trim().parse::<f64>().unwrap_or(0.0) as u64;
                        seen.lock().push(value.trim().to_string());
                        "RPRT 0\n".to_string()
                    } else {
                        "RPRT 0\n".to_string()
                    };
                    if out.write_all(reply.as_bytes()).is_err() {
                        break;
                    }
                }
            });
        }
    });
    (port, sets)
}

#[test]
fn qsy_waits_for_the_poller_instead_of_losing_the_radio() {
    let (port, sets) = slow_rigctld();
    let state = test_state();
    state.cat.lock().link = Some(RadioLink::Rigctld {
        host: "127.0.0.1".into(),
        port,
    });
    assert!(matches!(service_cat(&state), CatTick::Connected));
    let stop = Arc::new(AtomicBool::new(false));
    let poller = {
        let state = Arc::clone(&state);
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                service_cat(&state);
            }
        })
    };
    let mut failures = Vec::new();
    for n in 0..40u64 {
        let hz = 7_000_000.0 + n as f64 * 100.0;
        if let Err(err) = tune_radio_hz(&state, hz) {
            failures.push(err);
        }
        if let Err(err) = apply_skimmer_qsy(&state, 7_010_000.0 + n as f64 * 100.0) {
            failures.push(err);
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    stop.store(true, Ordering::Relaxed);
    poller.join().unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    // Every click and every logger QSY reached the radio.
    assert_eq!(sets.lock().len(), 80);
}

/// Audio still queued when the radio moves was heard on the old dial.
/// Decoding it after the move must not spot its stations on the new one.
#[test]
fn queued_audio_is_spotted_on_the_dial_it_was_heard_on() {
    let state = test_state();
    *state.dial_khz.lock() = 28_019.0;
    let tune = current_tune(&state, false);
    let rate = 8_000;
    let text = "CQ TEST K1ABC K1ABC TEST ".repeat(8);
    let mut station = Station::new(text.trim(), 1_100.0, 26.0, 12.0);
    station.seed = 4;
    let heard = render_audio(&[station], rate, 15.0, 0.05, 3);
    let quiet = render_audio(&[], rate, 14.0, 0.05, 5);
    let want_khz = tune.rf_hz(28_019_000.0, 1_100.0) / 1000.0;

    let queue = LiveQueue::new(rate, 60.0);
    let (before, in_flight) = heard.split_at(14 * rate as usize);
    queue.push_real(heard_now(&state, false), before);
    // The radio moves 11 kHz up. The last second of the old audio is
    // still on its way and arrives after the move.
    *state.dial_khz.lock() = 28_030.0;
    queue.push_real(heard_now(&state, false), in_flight);
    queue.push_real(heard_now(&state, false), &quiet);

    let mut monitor = Monitor::new(live_config(&state, rate, false));
    let taken = queue.take(Duration::ZERO).expect("audio");
    assert_eq!(taken.segments.len(), 2);
    // Decode in pieces, the way the live loop sees it.
    for segment in taken.segments {
        for (k, piece) in segment.i.chunks(rate as usize / 2).enumerate() {
            let one = live::Taken {
                segments: vec![live::Segment {
                    heard: segment.heard,
                    i: piece.to_vec(),
                    q: Vec::new(),
                    retuned: segment.retuned && k == 0,
                }],
                dropped: 0,
            };
            decode_live(&state, &queue, &mut monitor, one, false, None);
        }
    }
    let lines = state.spot_history.lock().lines();
    let spotted: Vec<f64> = lines
        .iter()
        .filter(|line| line.contains("K1ABC"))
        .filter_map(|line| line.split_whitespace().nth(3)?.parse().ok())
        .collect();
    assert!(!spotted.is_empty(), "K1ABC was not spotted: {lines:?}");
    for khz in spotted {
        assert!(
            (khz - want_khz).abs() < 0.15,
            "K1ABC spotted at {khz} kHz, heard at {want_khz:.1}: {lines:?}"
        );
    }
}

fn test_state() -> Arc<AppState> {
    test_state_auth(false, None)
}

fn test_state_auth(auth_required: bool, api_token: Option<String>) -> Arc<AppState> {
    test_state_with(auth_required, api_token, &[])
}

fn test_state_with(
    auth_required: bool,
    api_token: Option<String>,
    bands: &[String],
) -> Arc<AppState> {
    let (spots, _) = broadcast::channel(16);
    let (live, _) = broadcast::channel(16);
    let dial = Arc::new(Mutex::new(7000.0));
    Arc::new(AppState {
        spectrum: None,
        analysis: Mutex::new(None),
        spots,
        live,
        spot_history: Arc::new(Mutex::new(SpotHistory::new())),
        spotter: "N0CALL".into(),
        dial_khz: dial,
        logger: Arc::new(fathom_telnet::LoggerDesk::new()),
        cat: Mutex::new(CatSession {
            link: None,
            radio: None,
            state: "off".into(),
            error: None,
            frequency_hz: None,
            mode: None,
            backend: None,
            detail: None,
            busy: false,
        }),
        tune: Mutex::new(Tune::cw_audio()),
        tune_prefs: Mutex::new(TunePrefs {
            pitch_hz: 600.0,
            sideband: "auto".into(),
            dial_reference: "auto".into(),
        }),
        rtl_tune: Mutex::new(None),
        quality: Mutex::new(CopyLedger::default()),
        master: MasterList::default(),
        confirm: confirm_config(1, 1, 600, 0.2),
        input: Mutex::new(InputStatus {
            kind: "idle".into(),
            state: "idle".into(),
            error: None,
        }),
        audio: Mutex::new(AudioStatus {
            state: "off".into(),
            device: None,
            sample_rate: None,
            error: None,
        }),
        audio_generation: Mutex::new(0),
        audio_applied: Mutex::new(0),
        audio_switch: Mutex::new(None),
        audio_rate: Mutex::new(None),
        sensitivity: Mutex::new(1.0),
        noise_blanker: Mutex::new(BlankerLevel::Off),
        iq_balance: Mutex::new(false),
        iq_imbalance: Mutex::new(None),
        squelch_db: Mutex::new(None),
        decode_workers: 1,
        decoder_threads: AtomicUsize::new(0),
        rtl_hf: Mutex::new(fathom_server::rtl::RtlHf::default()),
        rtl_hf_tx: Mutex::new(None),
        capture_blocked: "",
        api_token,
        auth_required,
        config_path: Mutex::new(None),
        telnet_addr: "127.0.0.1:7300".into(),
        telnet_password_set: false,
        telnet_ready: Arc::new(AtomicBool::new(true)),
        telnet_clients: Arc::new(AtomicUsize::new(0)),
        last_sample_ms: AtomicU64::new(0),
        running_since_ms: AtomicU64::new(0),
        stall_reported: AtomicBool::new(false),
        bands: band_links(
            &fathom_server::iq_stream::BandSpec::parse_all(bands).unwrap(),
            true,
            240_000,
        ),
        shown_band: AtomicUsize::new(0),
        bands_sent: Mutex::new(SentSpots::default()),
        bands_shown: Mutex::new(Vec::new()),
        live_queue: Mutex::new(None),
        keep_minutes: 2,
        psk: fathomcw_pskreporter::PskReporter::start_to("Fathom test", "127.0.0.1:9".into()),
        station: fathom_server::station::StationSpots::start(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            9,
        ))),
        psk_grid: Mutex::new(String::new()),
        psk_antenna: Mutex::new(String::new()),
        cat_generation: AtomicU64::new(0),
        rigctld: fathomcw_rig::RigctldManager::new(),
        rigctld_config: None,
    })
}

fn w1amxy() -> Spot {
    Spot {
        callsign: "W1AMXY".into(),
        frequency_khz: 7000.4,
        rf_hz: 7_000_400.0,
        frequency_hz: 400.0,
        wpm: 18.0,
        snr_db: 24.0,
        time_utc: "1730".into(),
        text: "CQ DE W1AMXY W1AMXY".into(),
        confirmed: false,
        copies: 0,
        copies_needed: 0,
        in_master: false,
        stale: false,
        quality: fathom_core::SkimQuality::Valid,
    }
}

#[test]
fn a_confirmed_upload_stays_off_the_cluster() {
    let state = test_state();
    let mut decoded = analyze_placeholder();
    decoded.spots = vec![w1amxy_confirmed()];
    let value = store_local(&state, &decoded).unwrap();
    let spots = value["spots"].as_array().unwrap();
    assert!(spots
        .iter()
        .any(|spot| spot["callsign"] == "W1AMXY" && spot["confirmed"] == true));
    assert!(state.spot_history.lock().is_empty());
    let _ = state.spots.subscribe();
    send_cluster(&state, &[w1amxy_confirmed()]);
    assert_eq!(state.spot_history.lock().len(), 1);
}

fn w1amxy_confirmed() -> Spot {
    let mut spot = w1amxy();
    spot.confirmed = true;
    spot.copies = 2;
    spot.copies_needed = 2;
    spot
}

fn analyze_placeholder() -> Analysis {
    serde_json::from_value(json!({
        "sampleRate": 8000,
        "dialKhz": 7000.0,
        "spectrogram": {
            "sampleRate": 8000,
            "hop": 128,
            "bins": 1,
            "binHz": 10.0,
            "freqMinHz": 0.0,
            "dbMin": 0.0,
            "dbMax": 40.0,
            "columns": [0],
            "columnCount": 1
        },
        "channels": [],
        "spots": []
    }))
    .unwrap()
}

#[tokio::test]
async fn offline_upload_route_does_not_publish_spots() {
    let state = test_state();
    let app = router(state.clone(), PathBuf::from("web/dist"));
    let station = Station::new("CQ DE K8AXLR K8AXLR", 700.0, 22.0, 40.0);
    let audio = render_audio(&[station], 8_000, 12.0, 0.01, 3);
    let path = std::env::temp_dir().join(format!("fathom-upload-{}.wav", std::process::id()));
    write_wav(&path, 8_000, &audio).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/offline?format=wav&dialKhz=7000")
                .body(Body::from(bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    let calls: Vec<_> = value["spots"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|spot| spot["callsign"].as_str())
        .collect();
    assert!(
        calls.contains(&"K8AXLR"),
        "expected the upload to decode K8AXLR, got {value}"
    );
    assert!(
        state.spot_history.lock().is_empty(),
        "an upload must not become a telnet spot"
    );
}

#[test]
fn a_missing_rig_retries_and_a_fake_rigctld_sets_the_dial() {
    let state = test_state();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    state.cat.lock().link = Some(RadioLink::Rigctld {
        host: "127.0.0.1".into(),
        port,
    });
    assert!(matches!(service_cat(&state), CatTick::Retry));
    assert_eq!(state.cat.lock().state, "reconnecting");
    assert!(state.cat.lock().radio.is_none());

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        use std::io::{Read, Write};
        loop {
            let mut buf = Vec::new();
            let mut byte = [0_u8; 1];
            loop {
                let n = sock.read(&mut byte).unwrap_or(0);
                if n == 0 {
                    return;
                }
                buf.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
            }
            if buf.starts_with(b"f") {
                sock.write_all(b"14025000\n").unwrap();
            } else if buf.starts_with(b"m") {
                sock.write_all(b"USB\n").unwrap();
            } else {
                sock.write_all(b"RPRT 0\n").unwrap();
            }
        }
    });
    state.cat.lock().link = Some(RadioLink::Rigctld {
        host: "127.0.0.1".into(),
        port,
    });
    state.cat.lock().error = None;
    assert!(matches!(service_cat(&state), CatTick::Connected));
    let dial = *state.dial_khz.lock();
    assert!((dial - 14025.0).abs() < 0.01, "{dial}");
    assert_eq!(state.cat.lock().mode.as_deref(), Some("USB"));
    assert_eq!(state.tune.lock().sideband, Sideband::Usb);
    assert_eq!(state.tune.lock().dial, DialReference::SuppressedCarrier);
    assert_eq!(state.tune_prefs.lock().sideband, "auto");
}

/// A radio that loads the band's stored mode (LSB) when the dial moves
/// to another band, as the FT DX10 does.
fn band_memory_rigctld() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let sets = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sets);
    std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        use std::io::{Read, Write};
        let (mut hz, mut mode) = (28_090_000_u64, "CW");
        loop {
            let mut line = Vec::new();
            let mut byte = [0_u8; 1];
            loop {
                if sock.read(&mut byte).unwrap_or(0) == 0 {
                    return;
                }
                if byte[0] == b'\n' {
                    break;
                }
                line.push(byte[0]);
            }
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if line == "f" {
                sock.write_all(format!("{hz}\n").as_bytes()).unwrap();
            } else if line == "m" {
                sock.write_all(format!("{mode}\n500\n").as_bytes()).unwrap();
            } else if let Some(arg) = line.strip_prefix("F ") {
                let to = arg.trim().parse::<f64>().unwrap().round() as u64;
                if to / 1_000_000 != hz / 1_000_000 {
                    mode = "LSB";
                }
                hz = to;
                seen.lock().push(line.clone());
                sock.write_all(b"RPRT 0\n").unwrap();
            } else {
                sock.write_all(b"RPRT 0\n").unwrap();
            }
        }
    });
    (port, sets)
}

#[test]
fn a_logger_qsy_to_another_band_follows_the_bands_stored_mode() {
    let state = test_state();
    let (port, sets) = band_memory_rigctld();
    state.cat.lock().link = Some(RadioLink::Rigctld {
        host: "127.0.0.1".into(),
        port,
    });
    assert!(matches!(service_cat(&state), CatTick::Connected));
    assert_eq!(state.cat.lock().mode.as_deref(), Some("CW"));
    let note = apply_skimmer_qsy(&state, 14_053_615.0).unwrap();
    assert_eq!(note.as_deref(), Some("radio in LSB"));
    // CW puts the station on the dial; in LSB the dial goes the pitch above.
    let pitch = state.tune.lock().pitch_hz;
    let want = 14_053_615.0 + pitch;
    assert_eq!(
        *sets.lock(),
        ["F 14053615".to_string(), format!("F {want:.0}")]
    );
    assert!((*state.dial_khz.lock() - want / 1000.0).abs() < 1e-6);
    assert_eq!(state.tune.lock().sideband, Sideband::Lsb);
}

#[test]
fn a_blackholed_rig_does_not_stop_other_work() {
    let state = test_state();
    state.cat.lock().link = Some(RadioLink::Flrig {
        host: "192.0.2.1".into(),
        port: 12345,
    });
    let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let ticks_for_decoder = std::sync::Arc::clone(&ticks);
    let decoder = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(400) {
            ticks_for_decoder.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    });
    let started = std::time::Instant::now();
    assert!(matches!(service_cat(&state), CatTick::Retry));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(700),
        "CAT connect blocked the caller for {:?}",
        started.elapsed()
    );
    decoder.join().unwrap();
    assert!(
        ticks.load(std::sync::atomic::Ordering::Relaxed) > 20,
        "decoder-side work stalled while CAT was dialing"
    );
    assert_eq!(state.cat.lock().state, "reconnecting");
    assert!(state.cat.lock().radio.is_none());
}

#[test]
fn logger_marks_are_served_for_the_page() {
    let state = test_state();
    state
        .logger
        .mark("S52AMXB", 14017.0, "DUPE", SystemTime::now());
    state.logger.set_stopped(true);
    let value = logger_json(&state.logger);
    assert_eq!(value["stopped"], true);
    assert_eq!(value["marks"][0]["call"], "S52AMXB");
    assert_eq!(value["marks"][0]["code"], "DUPE");
}

#[test]
fn a_running_source_with_no_audio_is_reported_stalled_once() {
    let state = test_state();
    set_input(&state, "audio input", "running", None);
    note_sample(&state);
    assert_eq!(source_state(&state), "running");
    assert!(check_stall(&state).is_none());
    // Six seconds with nothing.
    let old = unix_now_ms() - 6_000;
    state.last_sample_ms.store(old, Ordering::Relaxed);
    state.running_since_ms.store(old, Ordering::Relaxed);
    assert_eq!(source_state(&state), "stalled");
    let sent = check_stall(&state).expect("stall reported");
    assert_eq!(sent["type"], "source");
    assert_eq!(sent["sourceState"], "stalled");
    assert!(sent["lastSampleAgeMs"].as_u64().unwrap() >= 6_000);
    assert!(check_stall(&state).is_none(), "reported once");
    // Audio again.
    note_sample(&state);
    assert_eq!(source_state(&state), "running");
    let back = check_stall(&state).expect("recovery reported");
    assert_eq!(back["sourceState"], "running");
    assert!(check_stall(&state).is_none());
    // A source that never delivered anything stalls too.
    let state = test_state();
    set_input(&state, "stdin pcm", "running", None);
    state
        .running_since_ms
        .store(unix_now_ms() - 10_000, Ordering::Relaxed);
    assert_eq!(source_state(&state), "stalled");
    // An idle source is not stalled.
    set_input(&state, "stdin pcm", "idle", Some("stdin closed".into()));
    assert_eq!(source_state(&state), "idle");
}

#[tokio::test]
async fn health_reports_source_audio_cat_and_telnet() {
    let state = test_state();
    state.input.lock().kind = "audio input".into();
    state.input.lock().state = "running".into();
    state.audio.lock().state = "running".into();
    state.audio.lock().device = Some("test".into());
    state.audio.lock().sample_rate = Some(48_000);
    note_sample(&state);
    let queue = Arc::new(LiveQueue::new(48_000, live::MAX_BEHIND_SEC));
    queue.push_real(heard_now(&state, false), &vec![0.0; 24_000]);
    queue.note_decode(48_000, Duration::from_millis(250), 4);
    *state.live_queue.lock() = Some(queue);
    state.decoder_threads.store(3, Ordering::Relaxed);
    let app = router(state, PathBuf::from("web/dist"));
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["source"], "audio input");
    assert_eq!(value["ok"], true);
    assert_eq!(value["sourceState"], "running");
    assert_eq!(value["audio"]["state"], "running");
    assert_eq!(value["audio"]["device"], "test");
    assert_eq!(value["cat"]["state"], "off");
    assert_eq!(value["telnet"]["state"], "listening");
    assert!(value["lastSampleAgeMs"].as_u64().is_some());
    assert_eq!(value["decoder"]["behindSec"], 0.5);
    assert_eq!(value["decoder"]["droppedSec"], 0.0);
    assert_eq!(value["decoder"]["maxBehindSec"], 2.0);
    assert_eq!(value["decoder"]["workers"], 3);
    assert_eq!(value["decoder"]["channels"], 4);
    assert_eq!(value["decoder"]["blockMs"], 250.0);
    assert_eq!(value["decoder"]["blockMsPeak"], 250.0);
    assert_eq!(value["decoder"]["blockSec"], 1.0);
    if cfg!(target_os = "linux") {
        assert!(value["memory"]["rssMb"].as_f64().unwrap() > 0.0);
        assert!(value["memory"]["peakRssMb"].as_f64().unwrap() > 0.0);
    }
    assert_eq!(value["decoder"]["load"], 0.25);
}

/// The setting reaches the running decoder, and health shows what the I/Q
/// input measured before any correction. Real audio reports nothing.
#[tokio::test]
async fn iq_balance_is_set_while_running_and_reported() {
    async fn body(state: &Arc<AppState>, request: Request<Body>) -> Value {
        let response = router(Arc::clone(state), PathBuf::from("web/dist"))
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
    }
    let health = || {
        Request::builder()
            .uri("/api/health")
            .body(Body::empty())
            .unwrap()
    };
    let state = test_state();
    assert_eq!(body(&state, health()).await["iqBalance"], Value::Null);

    // A tone 5 kHz up, with Q 1 dB low and 4 degrees out.
    let rate = 48_000_u32;
    let (gain, skew) = (10f32.powf(-1.0 / 20.0), 4f32.to_radians());
    let (i, q): (Vec<f32>, Vec<f32>) = (0..rate * 2)
        .map(|n| {
            let t = std::f32::consts::TAU * 5_000.0 * n as f32 / rate as f32;
            (0.3 * t.cos(), 0.3 * gain * (t + skew).sin())
        })
        .unzip();
    let mut monitor = Monitor::new(live_config(&state, rate, true));
    let queue = LiveQueue::new(rate, live::MAX_BEHIND_SEC);
    let mut feed = |state: &AppState| {
        for (i, q) in i.chunks(24_000).zip(q.chunks(24_000)) {
            queue.push_iq(heard_now(state, true), i, q);
            let taken = queue.take(Duration::from_millis(10)).expect("queued I/Q");
            decode_live(state, &queue, &mut monitor, taken, true, None);
        }
    };
    feed(&state);
    let off = body(&state, health()).await["iqBalance"].clone();
    assert_eq!(off["on"], false);
    assert_eq!(off["correcting"], false);
    let rejection = off["rejectionDb"].as_f64().unwrap();
    assert!((20.0..30.0).contains(&rejection), "{rejection}");

    let set = Request::builder()
        .method("POST")
        .uri("/api/listener")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"iqBalance":true}"#))
        .unwrap();
    assert_eq!(body(&state, set).await["iqBalance"], true);
    feed(&state);
    let on = body(&state, health()).await["iqBalance"].clone();
    assert_eq!(on["on"], true);
    assert_eq!(on["correcting"], true);
}

#[tokio::test]
async fn a_network_client_needs_the_api_token() {
    let state = test_state_auth(true, Some("secret".into()));
    let denied = router(Arc::clone(&state), PathBuf::from("web/dist"))
        .oneshot(tune_request(None, "10.1.2.3:9"))
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

    let allowed = router(Arc::clone(&state), PathBuf::from("web/dist"))
        .oneshot(tune_request(Some("secret"), "10.1.2.3:9"))
        .await
        .unwrap();
    assert_eq!(allowed.status(), StatusCode::OK);

    let local = router(state, PathBuf::from("web/dist"))
        .oneshot(tune_request(None, "127.0.0.1:9"))
        .await
        .unwrap();
    assert_eq!(local.status(), StatusCode::OK);
}

fn tune_request(token: Option<&str>, peer: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/tune")
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("x-api-token", token);
    }
    let mut request = builder
        .body(Body::from(
            r#"{"pitchHz":600,"sideband":"cw","dialReference":"carrier"}"#,
        ))
        .unwrap();
    let addr: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(addr));
    request
}

/// The kept audio decodes to what was sent, on the dial it was heard on, with
/// nothing spotted, and a network client gets none of it without the token.
#[tokio::test]
async fn recent_audio_can_be_copied_again_by_the_page_and_spots_nothing() {
    let state = test_state_auth(true, Some("secret".into()));
    *state.dial_khz.lock() = 7_030.0;
    let rate = 8_000;
    let mut station = Station::new("CQ TEST K1ABC K1ABC TEST", 1_100.0, 26.0, 20.0);
    station.seed = 4;
    let audio = render_audio(&[station], rate, 15.0, 0.05, 3);
    let queue = Arc::new(live_queue(&state, rate, false));
    for block in audio.chunks(2_000) {
        queue.push_real(heard_now(&state, false), block);
    }
    // The decoder fell far behind, but the replay still has all of it.
    assert!(queue.stats().dropped_sec > 10.0);
    *state.live_queue.lock() = Some(queue);
    assert_eq!(recent_value(&state)["seconds"], 15.0);

    let ask = |token: Option<&str>| {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/api/recent?seconds=60");
        if let Some(token) = token {
            builder = builder.header("x-api-token", token);
        }
        let mut request = builder.body(Body::empty()).unwrap();
        let peer: SocketAddr = "10.1.2.3:9".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        router(Arc::clone(&state), PathBuf::from("web/dist")).oneshot(request)
    };
    assert_eq!(ask(None).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let response = ask(Some("secret")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let line = body.iter().position(|&b| b == b'\n').unwrap();
    let about: Value = serde_json::from_slice(&body[..line]).unwrap();
    assert_eq!(about["clips"].as_array().unwrap().len(), 1);
    assert_eq!(about["clips"][0]["tune"]["dialKhz"], 7_030.0);
    let band = load_offline(&body[line + 1..], "wav", rate).unwrap();
    let copy =
        fathom_core::analyze_audio(&band.samples, band.sample_rate, &AnalyzeOptions::default());
    assert!(
        copy.channels.iter().any(|c| c.text.contains("K1ABC")),
        "{:?}",
        copy.channels.iter().map(|c| &c.text).collect::<Vec<_>>()
    );
    assert!(state.spot_history.lock().lines().is_empty());
}

#[tokio::test]
async fn apply_saves_cat_and_a_test_reads_the_fake_rig() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        use std::io::{Read, Write};
        let mut buf = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            if sock.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            buf.push(byte[0]);
            if byte[0] == b'\n' {
                if buf.starts_with(b"f") {
                    sock.write_all(b"14025000\n").unwrap();
                } else if buf.starts_with(b"m") {
                    sock.write_all(b"CW\n").unwrap();
                } else {
                    sock.write_all(b"RPRT 0\n").unwrap();
                }
                buf.clear();
            }
        }
    });
    let state = test_state();
    let path = std::env::temp_dir().join(format!("fathom-apply-{}.toml", std::process::id()));
    std::fs::write(&path, "call = \"N0CALL\"\n").unwrap();
    *state.config_path.lock() = Some(path.clone());
    let link = format!("rigctld:127.0.0.1:{port}");
    let response = router(Arc::clone(&state), PathBuf::from("web/dist"))
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/rig/test")
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"cat":"{link}"}}"#)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    assert!((value["frequencyHz"].as_f64().unwrap() - 14_025_000.0).abs() < 1.0);
    assert_eq!(value["mode"], "CW");
    assert_eq!(value["band"], "20");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        use std::io::{Read, Write};
        let mut buf = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            if sock.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            buf.push(byte[0]);
            if byte[0] == b'\n' {
                if buf.starts_with(b"f") {
                    sock.write_all(b"7000000\n").unwrap();
                } else if buf.starts_with(b"m") {
                    sock.write_all(b"CW\n").unwrap();
                } else {
                    sock.write_all(b"RPRT 0\n").unwrap();
                }
                buf.clear();
            }
        }
    });
    let link = format!("rigctld:127.0.0.1:{port}");
    let response = router(Arc::clone(&state), PathBuf::from("web/dist"))
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/rig/connect")
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"cat":"{link}"}}"#)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains(&link), "{saved}");
    assert!(saved.contains("N0CALL"), "{saved}");
    assert_eq!(state.cat.lock().state, "connected");
    assert!((*state.dial_khz.lock() - 7000.0).abs() < 0.01);
    let _ = std::fs::remove_file(&path);

    let denied = router(
        test_state_auth(true, Some("secret".into())),
        PathBuf::from("web/dist"),
    )
    .oneshot({
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/rig/connect")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"cat":""}"#))
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 8], 9))));
        request
    })
    .await
    .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn websocket_streams_waterfall_rows() {
    let state = test_state();
    let app = router(Arc::clone(&state), PathBuf::from("web/dist"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    let hello = socket.next().await.unwrap().unwrap();
    let hello = hello.to_text().unwrap();
    assert!(hello.contains("hello"), "{hello}");
    let payload = json!({
        "type": "update",
        "update": {
            "columns": [{"tSec": 0.1, "db": [1, 2, 3]}],
            "channels": [{
                "id": 1,
                "frequencyHz": 700.0,
                "wpm": 18.0,
                "snrDb": 12.0,
                "text": "CQ DE W1AMXY",
                "chars": [],
                "callsigns": ["W1AMXY"]
            }],
            "spots": [],
            "bins": 3,
            "binHz": 10.0,
            "freqMinHz": 0.0,
            "sampleRate": 8000,
            "dialKhz": 7000.0
        }
    });
    state.live.send(payload.to_string()).unwrap();
    let frame = tokio::time::timeout(Duration::from_secs(2), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = frame.to_text().unwrap().to_string();
    assert!(text.contains("CQ DE W1AMXY"), "{text}");
    assert!(text.contains("columns"), "{text}");
}

/// A logger's `SKIMMER/QSY` puts the station on the sidetone, like a click.
#[test]
fn logger_qsy_moves_the_rtl_center_by_the_pitch() {
    let state = test_state();
    let (tx, rx) = std::sync::mpsc::channel();
    *state.rtl_tune.lock() = Some(tx);
    apply_skimmer_qsy(&state, 14_025_000.0).unwrap();
    assert_eq!(rx.try_recv().unwrap(), 14_024_400, "600 Hz below on CW");
    *state.tune.lock() = tune_from_flags(700.0, "lsb", "suppressed", None).unwrap();
    apply_skimmer_qsy(&state, 7_025_000.0).unwrap();
    assert_eq!(
        rx.try_recv().unwrap(),
        7_025_700,
        "LSB puts the center above"
    );
}

/// With no radio and no rtl_tcp stream, a logger's QSY is refused, so the
/// telnet port can tell the logger instead of acking a tune that never happened.
#[test]
fn logger_qsy_with_no_radio_is_refused() {
    let state = test_state();
    let err = apply_skimmer_qsy(&state, 14_025_000.0).unwrap_err();
    assert!(err.contains("no radio"), "{err}");
}

#[test]
fn logger_qsy_dial_matches_click_to_tune_on_a_radio() {
    let state = test_state();
    *state.tune.lock() = tune_from_flags(600.0, "usb", "suppressed", None).unwrap();
    assert_eq!(skimmer_qsy_dial(&state, 14_025_000.0, true), 14_024_400.0);
    *state.tune.lock() = tune_from_flags(600.0, "cw", "carrier", None).unwrap();
    assert_eq!(skimmer_qsy_dial(&state, 14_025_000.0, true), 14_025_000.0);
}

/// Plays stations into a stream, one after another, faster than real time.
struct Radio {
    server: fathom_stream::StreamServer,
    epoch: u64,
    sent: u64,
    /// Overloaded samples in each block.
    clipped: u32,
}

impl Radio {
    const RATE: u32 = 48_000;

    fn start(addr: &str) -> Self {
        let offer = fathom_stream::StreamOffer::new(fathom_stream::Payload::Iq, Self::RATE);
        // The port may still be closing after a restart.
        let server = (0..50)
            .find_map(|_| {
                let server =
                    fathom_stream::StreamServer::bind(addr.parse().unwrap(), vec![offer.clone()]);
                if server.is_err() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                server.ok()
            })
            .expect("a free port");
        Self {
            server,
            epoch: 0,
            sent: 0,
            clipped: 0,
        }
    }

    fn play(&mut self, state: &AppState, center_khz: f64, call: &str, khz: f64) {
        self.epoch += 1;
        let text = format!("CQ TEST {call} {call} TEST ").repeat(4);
        let mut station = Station::new(
            text.trim(),
            ((khz - center_khz) * 1000.0) as f32,
            28.0,
            15.0,
        );
        station.seed = 4;
        let (i, q) = fathom_core::render_iq(&[station], Self::RATE, 16.0, 0.02, 3);
        for (i, q) in i.chunks(2_400).zip(q.chunks(2_400)) {
            let block = fathom_stream::Block {
                epoch: self.epoch,
                start_sample: self.sent,
                center_hz: Some(center_khz * 1000.0),
                utc_ns: None,
                gain_db: None,
                clipped: self.clipped,
                discontinuity: false,
                payload: fathom_stream::Payload::Iq,
                values: i.iter().zip(q).flat_map(|(i, q)| [*i, *q]).collect(),
            };
            self.sent += i.len() as u64;
            self.server.publish(block).unwrap();
            // Twice real time, or slower on a busy machine: a decoder that falls
            // two seconds behind leaves audio out, and with it a copy.
            std::thread::sleep(Duration::from_millis(25));
            for _ in 0..500 {
                let bands = bands_value(state);
                let mut bands = bands.as_array().unwrap().iter();
                let behind = |band: &Value| band["decoder"]["behindSec"].as_f64();
                if bands.all(|band| behind(band).unwrap_or(0.0) < 1.0) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Two radios on two bands, one of them read twice where slices overlap,
/// feed one spot list. Each spot has its own band's frequency and goes out
/// once, through a retune and through a radio that goes away and returns.
#[tokio::test(flavor = "multi_thread")]
async fn several_bands_share_one_spot_list() {
    let mut forty = Radio::start("127.0.0.1:0");
    let mut twenty = Radio::start("127.0.0.1:0");
    let (a, b) = (forty.server.local_addr(), twenty.server.local_addr());
    let mut state = test_state_with(
        false,
        None,
        &[
            format!("{a}@7030"),
            format!("{b}"),
            // Also hears 7031 kHz.
            format!("{a}@7036"),
        ],
    );
    // The default: a call needs two copies.
    Arc::get_mut(&mut state).unwrap().confirm = confirm_config(2, 1, 600, 0.2);
    spawn_streams(&state);
    let ready = |radio: &Radio, clients| {
        radio
            .server
            .wait_for_clients(clients, Duration::from_secs(10))
    };
    assert!(ready(&forty, 2) && ready(&twenty, 1));
    let lines = Arc::new(Mutex::new(std::collections::BTreeMap::new()));
    let (mut live, kept) = (state.live.subscribe(), Arc::clone(&lines));
    tokio::spawn(async move {
        loop {
            match live.recv().await {
                Ok(text) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if message["type"] == "band" {
                        let band = &message["band"];
                        kept.lock()
                            .insert(band["index"].as_u64().unwrap(), band.clone());
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });

    // At least 1.5 s, so a spot that should not be there would show, and
    // longer when a busy computer has not made the expected ones yet.
    let settle = |spots: usize| {
        std::thread::sleep(Duration::from_millis(1_500));
        for _ in 0..200 {
            if state.spot_history.lock().lines().len() >= spots {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(|| forty.play(&state, 7_035.0, "K1ABC", 7_031.0));
        scope.spawn(|| twenty.play(&state, 14_030.0, "W1AMXY", 14_035.5));
    });
    settle(2);
    let health: Value = bands_value(&state);
    for (index, center) in [(0, 7_030.0), (1, 14_030.0), (2, 7_036.0)] {
        let band = &health[index];
        assert_eq!(band["state"], "running", "{health}");
        assert_eq!(band["centerKhz"], center);
        assert!(band["decoder"]["blockMsAvg"].as_f64().unwrap() > 0.0);
    }
    assert_eq!(health[0]["band"], "40");
    assert_eq!(health[1]["band"], "20");
    assert_eq!(health[1]["overloaded"], false);
    // Only the bands of the receiver that is overloaded say so.
    forty.clipped = 3;
    forty.play(&state, 7_035.0, "", 7_031.0);
    let health = bands_value(&state);
    let over: Vec<_> = (0..3).map(|n| &health[n]["overloaded"]).collect();
    assert_eq!(over, [true, false, true]);
    forty.clipped = 0;
    // The page follows the first band, and gets small lines of the others.
    assert_eq!(*state.dial_khz.lock(), 7_030.0);
    let lines = lines.lock().clone();
    assert_eq!(lines.keys().copied().collect::<Vec<_>>(), [1, 2]);
    let (low, high) = (lines[&1]["lowHz"].as_f64(), lines[&1]["highHz"].as_f64());
    assert!(low.unwrap() < 14_030_000.0 && high.unwrap() > 14_030_000.0);

    // The 20 m radio retunes, and the 40 m one leaves its slices behind.
    std::thread::scope(|scope| {
        scope.spawn(|| twenty.play(&state, 14_050.0, "K1AMXT", 14_041.0));
        scope.spawn(|| forty.play(&state, 10_110.0, "K1AMXT", 10_112.0));
    });
    settle(3);
    let health = bands_value(&state);
    assert_eq!(health[0]["state"], "outside", "{health}");
    assert_eq!(health[1]["centerKhz"], 14_050.0);
    assert_eq!(state.input.lock().state, "running");

    // The 20 m radio goes away and comes back on another frequency.
    drop(twenty);
    settle(3);
    assert_eq!(bands_value(&state)[1]["state"], "reconnecting");
    let mut twenty = Radio::start(&b.to_string());
    assert!(ready(&twenty, 1), "did not reconnect");
    twenty.play(&state, 21_030.0, "K1ABC", 21_026.0);
    settle(4);

    let mut heard: Vec<(String, f64)> = state
        .spot_history
        .lock()
        .lines()
        .iter()
        .map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            (words[4].to_owned(), words[3].parse().unwrap())
        })
        .collect();
    heard.sort_by(|a, b| a.1.total_cmp(&b.1));
    let want = [
        ("K1ABC", 7_031.0),
        ("W1AMXY", 14_035.5),
        ("K1AMXT", 14_041.0),
        ("K1ABC", 21_026.0),
    ];
    assert_eq!(heard.len(), want.len(), "{heard:?}");
    for (got, want) in heard.iter().zip(want) {
        assert_eq!(got.0, want.0, "{heard:?}");
        assert!((got.1 - want.1).abs() < 0.15, "{heard:?}");
    }
    // Spots from the other bands reach the page too.
    assert!(state
        .bands_shown
        .lock()
        .iter()
        .any(|spot| spot.callsign == "K1ABC" && spot.frequency_khz > 21_000.0));
}

/// Two dongles, each on its own band. Each is tuned to it, both feed the one
/// spot list, a new gain reaches both, and the page draws the band asked for.
#[tokio::test(flavor = "multi_thread")]
async fn two_dongles_copy_two_bands() {
    use std::io::{Read, Write};
    const RATE: u32 = 240_000;
    let dongle = |call: &'static str, offset_hz: f32| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let commands = Arc::new(Mutex::new(Vec::<(u8, u32)>::new()));
        let seen = Arc::clone(&commands);
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.write_all(b"RTL0\0\0\0\0\0\0\0\0").unwrap();
            let mut from = sock.try_clone().unwrap();
            std::thread::spawn(move || {
                let mut packet = [0_u8; 5];
                while from.read_exact(&mut packet).is_ok() {
                    let value = u32::from_be_bytes(packet[1..].try_into().unwrap());
                    seen.lock().push((packet[0], value));
                }
            });
            let text = format!("CQ TEST {call} {call} TEST ").repeat(4);
            let station = Station::new(text.trim(), offset_hz, 28.0, 15.0);
            let (i, q) = fathom_core::render_iq(&[station], RATE, 16.0, 0.02, 3);
            let byte = |v: f32| (v * 127.5 + 127.5).round().clamp(0.0, 255.0) as u8;
            let bytes: Vec<u8> = i
                .iter()
                .zip(&q)
                .flat_map(|(i, q)| [byte(i * 0.5), byte(q * 0.5)])
                .collect();
            // As fast as a dongle. A slow computer still drops some of it, so
            // the station goes on calling for longer than the test waits.
            for part in std::iter::repeat_n(&bytes, 8).flat_map(|b| b.chunks(RATE as usize / 5)) {
                if sock.write_all(part).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        (addr, commands)
    };
    let (forty, forty_told) = dongle("K1ABC", 2_000.0);
    let (twenty, twenty_told) = dongle("W1AMXY", -3_500.0);
    let state = test_state_with(
        false,
        None,
        &[
            format!("rtl_tcp://{forty}@7030"),
            format!("rtl_tcp://{twenty}@14030/48"),
        ],
    );
    spawn_streams(&state);
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..1_200 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{what}: {}", bands_value(&state));
    };
    let heard = |call: &str, khz: &str| {
        let history = state.spot_history.lock();
        let found = history
            .lines()
            .iter()
            .any(|line| line.contains(call) && line.contains(khz));
        found
    };
    wait("both bands", &|| {
        heard("K1ABC", "7032.0") && heard("W1AMXY", "14026.5")
    });
    let last = |told: &Mutex<Vec<(u8, u32)>>, command: u8| {
        let told = told.lock();
        let found = told.iter().rev().find(|(c, _)| *c == command);
        found.map(|(_, value)| *value)
    };
    assert_eq!(last(&forty_told, 1), Some(7_030_000));
    assert_eq!(last(&twenty_told, 1), Some(14_030_000));
    state.rtl_hf.lock().gain_db = Some(20.0);
    wait("the gain", &|| {
        [&forty_told, &twenty_told]
            .iter()
            .all(|told| last(told, 4) == Some(200))
    });

    let drawn = |khz: f64| {
        let shown = state.analysis.lock().clone().unwrap_or_default();
        shown["update"]["dialKhz"] == khz
    };
    wait("the first band on the page", &|| drawn(7_030.0));
    assert!(show_band(&state, 1));
    assert!(!show_band(&state, 2));
    wait("the other band on the page", &|| drawn(14_030.0));
    assert_eq!(*state.dial_khz.lock(), 14_030.0);
    let bands = bands_value(&state);
    assert_eq!(bands[0]["shown"], false);
    assert_eq!(bands[1]["shown"], true);
    // Both go on copying.
    assert_eq!(bands[0]["state"], "running");
}

#[test]
fn decoder_threads_are_shared_between_bands() {
    assert_eq!(stream_input::band_workers(6, 1), 6);
    assert_eq!(stream_input::band_workers(6, 4), 1);
    assert_eq!(stream_input::band_workers(1, 3), 1);
    assert!(stream_input::band_workers(0, 1) >= 1);
}

#[test]
fn a_stream_listener_names_its_source() {
    let file = config::FileConfig {
        iq_stream: Some(vec!["127.0.0.1:7312@7030".into(), "127.0.0.1:7313".into()]),
        ..config::FileConfig::default()
    };
    let args = config::resolve(&ServeOverrides::default(), &file, None).unwrap();
    assert_eq!(args.iq_stream.len(), 2);
    assert_eq!(live_source(&args), "I/Q stream");
    assert_eq!(
        capture_block_reason(&args),
        "This listener is on an I/Q stream."
    );
    // Flags replace the file's list, and only this computer is read.
    let flags = ServeOverrides {
        iq_stream: vec!["192.0.2.1:7312".into()],
        ..ServeOverrides::default()
    };
    assert!(config::resolve(&flags, &file, None).is_err());
    assert!(ServeSettings::defaults().iq_stream.is_empty());
}

/// A made-up TCI radio on 7035 kHz. It keeps every command it is told.
fn tci_radio(
    listener: std::net::TcpListener,
    told: &Mutex<Vec<String>>,
    play: impl FnOnce(&mut dyn FnMut(tungstenite::Message)),
) {
    let (stream, _) = listener.accept().unwrap();
    drop(listener);
    let mut socket = tungstenite::accept(stream).unwrap();
    for text in [
        "VFO_LIMITS:10000,30000000;",
        "device:TEST RADIO;",
        "protocol:Test,2.1;DDS:0,14030000;dds:1,7035000;TRX:1,false;",
        "ready;",
    ] {
        socket.send(tungstenite::Message::text(text)).unwrap();
    }
    let read = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>| match socket.read() {
        Ok(tungstenite::Message::Text(text)) => told.lock().push(text.to_string()),
        Ok(_) | Err(tungstenite::Error::Io(_)) => {}
        Err(err) => panic!("{err}"),
    };
    while told.lock().len() < 2 {
        read(&mut socket);
    }
    let wait = Some(Duration::from_millis(1));
    socket.get_ref().set_read_timeout(wait).unwrap();
    let mut sent = 0;
    play(&mut |message| {
        socket.send(message).unwrap();
        sent += 1;
        // A wait takes some milliseconds, however short it is asked for.
        if sent % 16 == 0 {
            read(&mut socket);
        }
    });
}

/// One block of I/Q as TCI has it.
fn tci_block(receiver: u32, kind: u32, i: &[f32], q: &[f32]) -> tungstenite::Message {
    let mut bytes = Vec::new();
    for word in [receiver, 48_000, 3, 0, 0, 2 * i.len() as u32, kind, 2] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.resize(64, 0);
    for (i, q) in i.iter().zip(q) {
        bytes.extend(i.to_le_bytes());
        bytes.extend(q.to_le_bytes());
    }
    tungstenite::Message::binary(bytes)
}

/// A network radio is copied, its retune followed, its own transmissions left
/// out and its display given the spots. It is told nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_tci_radio_is_copied_and_never_tuned_or_keyed() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = test_state_with(false, None, &[format!("tci://{addr}/1")]);
    Arc::get_mut(&mut state).unwrap().confirm = confirm_config(2, 1, 600, 0.2);
    let told = Mutex::new(Vec::new());
    let station = |call: &str, offset_hz: f32| {
        let text = format!("CQ TEST {call} {call} TEST ").repeat(4);
        let mut station = Station::new(text.trim(), offset_hz, 28.0, 15.0);
        station.seed = 4;
        fathom_core::render_iq(&[station], 48_000, 24.0, 0.02, 3)
    };
    let (first, second) = (station("K1ABC", -4_000.0), station("W1AMXY", 5_000.0));
    let play =
        |out: &mut dyn FnMut(tungstenite::Message), (i, q): &(Vec<f32>, Vec<f32>), blocks| {
            for (i, q) in i.chunks(1_024).zip(q.chunks(1_024)).take(blocks) {
                // No faster than this computer decodes: a decoder more than two
                // seconds behind leaves audio out, and with it a copy.
                while bands_value(&state)[0]["decoder"]["behindSec"]
                    .as_f64()
                    .is_some_and(|behind| behind > 0.5)
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                // Another receiver and the audio of this one are not its I/Q.
                out(tci_block(0, 0, i, q));
                out(tci_block(1, 1, i, q));
                out(tci_block(1, 0, i, q));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
    spawn_streams(&state);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            tci_radio(listener, &told, |out| {
                play(out, &first, usize::MAX);
                // The operator answers. This is not a station to spot.
                out(tungstenite::Message::text("TRX:1,true;"));
                play(out, &second, 400);
                out(tungstenite::Message::text("TRX:1,false;"));
                out(tungstenite::Message::text("DDS:1,7050000;"));
                play(out, &second, usize::MAX);
                let quiet = vec![0.0; 1_024];
                for _ in 0..200 {
                    out(tci_block(1, 0, &quiet, &quiet));
                    std::thread::sleep(Duration::from_millis(20));
                    if told.lock().iter().any(|text| text.contains("W1AMXY")) {
                        break;
                    }
                }
            });
        });
    });
    let told = told.into_inner();
    assert_eq!(told[..2], ["IQ_SAMPLERATE:192000;", "IQ_START:1;"]);
    let spots: Vec<(&str, f64)> = told[2..]
        .iter()
        .map(|text| {
            let args: Vec<&str> = text.strip_prefix("SPOT:").unwrap().split(',').collect();
            assert_eq!(args[1], "CW");
            (args[0], args[2].parse::<f64>().unwrap() / 1000.0)
        })
        .collect();
    // Nothing from 7040 kHz, where the radio itself transmitted.
    for want in [("K1ABC", 7_031.0), ("W1AMXY", 7_055.0)] {
        assert!(spots.contains(&want), "{told:?}");
    }
    assert!(
        spots
            .iter()
            .all(|(_, khz)| [7_031.0, 7_055.0].contains(khz)),
        "{told:?}"
    );
    let health = bands_value(&state);
    assert_eq!(health[0]["address"], format!("tci://{addr}/1"));
    assert_eq!(health[0]["centerKhz"], 7_050.0);
}

#[test]
fn a_small_line_keeps_the_strongest_signals_and_their_place() {
    let column = |at: usize, level: u8| {
        let mut db = vec![5; 2_000];
        db[at] = level;
        fathom_core::SpectrumColumn { t_sec: 0.0, db }
    };
    let update = fathom_core::MonitorUpdate {
        columns: vec![column(500, 200), column(1_999, 90)],
        channels: Vec::new(),
        spots: Vec::new(),
        bins: 2_000,
        bin_hz: 10.0,
        freq_min_hz: -10_000.0,
        sample_rate: 24_000,
        dial_khz: 7_030.0,
        db_min: -120.0,
        db_max: -20.0,
    };
    let line = band_line(&update, 3).unwrap()["band"].clone();
    assert_eq!(
        (&line["index"], &line["lowHz"]),
        (&json!(3), &json!(7_020_000.0))
    );
    assert_eq!(line["highHz"], 7_040_000.0);
    assert_eq!(line["levels"].as_array().unwrap().len(), 500);
    assert_eq!(
        (&line["levels"][125], &line["levels"][499]),
        (&json!(200), &json!(90))
    );
    let empty = fathom_core::MonitorUpdate {
        columns: Vec::new(),
        ..update
    };
    assert!(band_line(&empty, 3).is_none());
}
