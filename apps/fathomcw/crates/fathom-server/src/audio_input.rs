use super::*;

enum AudioNext {
    Switch(AudioChoice),
    Reopen,
    Stop,
}

pub(super) fn run_audio(state: Arc<AppState>, commands: Receiver<AudioChoice>) {
    let mut want = match commands.recv() {
        Ok(choice) => choice,
        Err(_) => return,
    };
    // Device needle that is actually open, so a failed switch can go back.
    let mut opened: Option<Option<String>> = None;
    let mut delay = Duration::from_secs(1);
    loop {
        let rate = *state.audio_rate.lock();
        match fathom_server::audio::start(want.device.as_deref(), rate) {
            Ok(capture) => {
                let name = capture.device_name.clone();
                let rate = capture.sample_rate;
                opened = Some(want.device.clone());
                note_audio(&state, &name, "", want.generation, "running", Some(rate));
                println!("listening on {name} at {rate} Hz");
                delay = Duration::from_secs(1);
                match pump_audio(&state, &capture, &commands) {
                    AudioNext::Switch(next) => want = next,
                    AudioNext::Reopen => {
                        let err = state
                            .audio
                            .lock()
                            .error
                            .clone()
                            .unwrap_or_else(|| "audio device closed".into());
                        eprintln!("audio: {err}; retrying in {}s", delay.as_secs());
                        note_audio(
                            &state,
                            &name,
                            &err,
                            want.generation,
                            "reconnecting",
                            Some(rate),
                        );
                        match wait_audio(&commands, delay) {
                            AudioNext::Switch(next) => want = next,
                            AudioNext::Stop => return,
                            AudioNext::Reopen => delay = next_delay(delay),
                        }
                    }
                    AudioNext::Stop => return,
                }
            }
            Err(err) => {
                eprintln!("audio: {err}; retrying in {}s", delay.as_secs());
                let generation = want.generation;
                let previous = opened.clone().filter(|device| device != &want.device);
                if let Some(previous) = previous {
                    let rate = *state.audio_rate.lock();
                    if let Ok(capture) = fathom_server::audio::start(previous.as_deref(), rate) {
                        let name = capture.device_name.clone();
                        let rate = capture.sample_rate;
                        let message = format!("{err} Still listening on {name}.");
                        note_audio(&state, &name, &message, generation, "running", Some(rate));
                        match pump_audio(&state, &capture, &commands) {
                            AudioNext::Switch(next) => {
                                want = next;
                                continue;
                            }
                            AudioNext::Reopen => {
                                want.device = previous;
                                continue;
                            }
                            AudioNext::Stop => return,
                        }
                    }
                }
                note_audio(&state, "", &err, generation, "reconnecting", None);
                match wait_audio(&commands, delay) {
                    AudioNext::Switch(next) => {
                        want = next;
                        delay = Duration::from_secs(1);
                    }
                    AudioNext::Stop => return,
                    AudioNext::Reopen => delay = next_delay(delay),
                }
            }
        }
    }
}

/// Sleep, but wake up if the UI asks for a different device.
fn wait_audio(commands: &Receiver<AudioChoice>, delay: Duration) -> AudioNext {
    match commands.recv_timeout(delay) {
        Ok(choice) => AudioNext::Switch(choice),
        Err(RecvTimeoutError::Timeout) => AudioNext::Reopen,
        Err(RecvTimeoutError::Disconnected) => AudioNext::Stop,
    }
}

fn pump_audio(
    state: &AppState,
    capture: &fathom_server::audio::Capture,
    commands: &Receiver<AudioChoice>,
) -> AudioNext {
    let mut monitor = Monitor::new(live_config(state, capture.sample_rate, false));
    let queue = Arc::new(LiveQueue::new(capture.sample_rate, live::MAX_BEHIND_SEC));
    *state.live_queue.lock() = Some(Arc::clone(&queue));
    loop {
        let mut event = capture.samples.recv_timeout(Duration::from_millis(50));
        // Everything the capture delivered while the last rescan ran goes in
        // one push, and only the newest audio is kept if that is too much.
        while let Ok(CaptureEvent::Samples(block)) = &event {
            queue.push_real(heard_now(state, false), block);
            event = match capture.samples.try_recv() {
                Ok(next) => Ok(next),
                Err(mpsc::TryRecvError::Empty) => Err(RecvTimeoutError::Timeout),
                Err(mpsc::TryRecvError::Disconnected) => Err(RecvTimeoutError::Disconnected),
            };
        }
        if let Some(taken) = queue.take(Duration::ZERO) {
            decode_live(state, &queue, &mut monitor, taken, false, None);
        }
        match event {
            Ok(CaptureEvent::Samples(_)) => {}
            Ok(CaptureEvent::Fault(err)) => {
                {
                    let mut audio = state.audio.lock();
                    audio.state = "reconnecting".into();
                    audio.error = Some(err);
                }
                return AudioNext::Reopen;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return AudioNext::Reopen,
        }
        match newest_choice(commands) {
            Ok(Some(next)) => return AudioNext::Switch(next),
            Ok(None) => {}
            Err(()) => return AudioNext::Stop,
        }
    }
}

/// `Err` means the UI side is gone and no newer choice was waiting.
fn newest_choice(commands: &Receiver<AudioChoice>) -> Result<Option<AudioChoice>, ()> {
    let mut latest = None;
    loop {
        match commands.try_recv() {
            Ok(choice) => latest = Some(choice),
            Err(mpsc::TryRecvError::Empty) => return Ok(latest),
            Err(mpsc::TryRecvError::Disconnected) => {
                return if latest.is_some() {
                    Ok(latest)
                } else {
                    Err(())
                };
            }
        }
    }
}

fn note_audio(
    state: &AppState,
    device: &str,
    error: &str,
    generation: u64,
    status: &str,
    sample_rate: Option<u32>,
) {
    {
        let mut audio = state.audio.lock();
        if !device.is_empty() {
            audio.device = Some(device.to_string());
        }
        audio.error = if error.is_empty() {
            None
        } else {
            Some(error.to_string())
        };
        audio.state = status.to_string();
        if let Some(rate) = sample_rate {
            audio.sample_rate = Some(rate);
        }
    }
    let kind = "audio input";
    set_input(
        state,
        kind,
        status,
        if error.is_empty() {
            None
        } else {
            Some(error.to_string())
        },
    );
    {
        let mut slot = state.audio_applied.lock();
        *slot = generation;
    }
}
