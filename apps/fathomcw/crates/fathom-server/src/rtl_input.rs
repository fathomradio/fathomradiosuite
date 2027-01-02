use super::*;

pub(super) fn spawn_rtl(
    state: Arc<AppState>,
    addr: String,
    center_hz: u64,
    rtl_rate: u32,
    width_khz: u32,
) {
    tokio::task::spawn_blocking(move || {
        let mut delay = Duration::from_secs(1);
        loop {
            let stop = run_rtl_session(&state, &addr, center_hz, rtl_rate, width_khz);
            if stop.streamed {
                delay = Duration::from_secs(1);
            }
            eprintln!("rtl_tcp: {}; retrying in {}s", stop.error, delay.as_secs());
            set_input(&state, "rtl_tcp", "reconnecting", Some(stop.error));
            std::thread::sleep(delay);
            delay = next_delay(delay);
        }
    });
}

struct RtlStop {
    error: String,
    streamed: bool,
}

fn run_rtl_session(
    state: &AppState,
    addr: &str,
    center_hz: u64,
    rtl_rate: u32,
    width_khz: u32,
) -> RtlStop {
    let mut rtl = match RtlTcp::connect(addr, center_hz as u32, rtl_rate) {
        Ok(rtl) => rtl,
        Err(err) => {
            return RtlStop {
                error: err,
                streamed: false,
            }
        }
    };
    let factor = (rtl_rate / (width_khz * 1_000)).max(1) as usize;
    let out_rate = rtl_rate / factor as u32;
    println!("rtl_tcp {addr} at {rtl_rate} Hz, watching the center {out_rate} Hz");
    *state.dial_khz.lock() = center_hz as f64 / 1000.0;
    let (tx, rx) = std::sync::mpsc::channel();
    *state.rtl_tune.lock() = Some(tx);
    let (hf_tx, hf_rx) = std::sync::mpsc::channel();
    *state.rtl_hf_tx.lock() = Some(hf_tx);
    let initial_hf = state.rtl_hf.lock().clone();
    if let Err(err) = rtl.apply_hf(&initial_hf) {
        tracing::warn!(%err, "rtl_tcp HF setup");
    }
    let _clear = RtlTuneGuard(state);
    set_input(state, "rtl_tcp", "running", None);
    let queue = Arc::new(live_queue(state, out_rate, true));
    *state.live_queue.lock() = Some(Arc::clone(&queue));
    std::thread::scope(|scope| {
        // Decoding runs beside the reader, so the socket is drained while a
        // rescan runs.
        scope.spawn(|| {
            let mut monitor = Monitor::new(live_config(state, out_rate, true));
            loop {
                match queue.take(Duration::from_secs(1)) {
                    Some(taken) => decode_live(state, &queue, &mut monitor, taken, true, None),
                    None if queue.is_closed() => break,
                    None => {}
                }
            }
        });
        let stop = read_rtl(state, &mut rtl, &queue, &rx, &hf_rx, factor);
        queue.close();
        stop
    })
}

fn read_rtl(
    state: &AppState,
    rtl: &mut RtlTcp,
    queue: &LiveQueue,
    rx: &Receiver<u64>,
    hf_rx: &Receiver<fathom_server::rtl::RtlHf>,
    factor: usize,
) -> RtlStop {
    let mut decimator = IqDecimator::new(factor);
    loop {
        while let Ok(hz) = rx.try_recv() {
            if let Err(err) = rtl.set_frequency(hz as u32) {
                tracing::warn!(%err, "rtl_tcp tune");
            }
            *state.dial_khz.lock() = hz as f64 / 1000.0;
        }
        while let Ok(hf) = hf_rx.try_recv() {
            if let Err(err) = rtl.apply_hf(&hf) {
                tracing::warn!(%err, "rtl_tcp HF setup");
            } else {
                *state.rtl_hf.lock() = hf;
            }
        }
        let read = rtl.read_iq(factor * 4096);
        let (i, q) = match read {
            Ok(pair) => pair,
            Err(err) => {
                return RtlStop {
                    error: err,
                    streamed: true,
                }
            }
        };
        let (i, q) = decimator.push(&i, &q);
        queue.push_iq(heard_now(state, true), &i, &q);
    }
}

struct RtlTuneGuard<'a>(&'a AppState);

impl Drop for RtlTuneGuard<'_> {
    fn drop(&mut self) {
        {
            let mut slot = self.0.rtl_tune.lock();
            *slot = None;
        }
    }
}
