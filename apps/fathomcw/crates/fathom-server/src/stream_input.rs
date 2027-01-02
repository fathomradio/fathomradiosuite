use super::*;
use fathom_server::iq_stream::{address_of, Band, BandSpec, Heard as Cut, Source};
use fathom_server::radio_iq::{RadioClient, Shown};
use fathom_server::receiver::Receiver;
use fathom_server::rtl::{RtlHf, RtlTcp};
use fathom_stream::{Block, Event, Payload, StreamClient, StreamRequest};
use std::collections::VecDeque;

/// The source name shown while bands are read from I/Q streams.
pub(super) const STREAM_SOURCE: &str = "I/Q stream";

/// One band this listener copies.
pub(super) struct BandLink {
    pub spec: BandSpec,
    /// Its place in the list. The page draws one of them.
    pub index: usize,
    /// Samples a second asked of a dongle.
    pub rtl_rate: u32,
    /// Each band confirms its own copies: hearing one transmission on two
    /// bands is not two copies.
    pub ledger: Mutex<CopyLedger>,
    pub status: Mutex<BandStatus>,
    /// Spots for the radio's own display, when the operator asked for them.
    pub to_radio: Option<Mutex<VecDeque<Shown>>>,
}

/// An overload is reported this much longer, so that a page that asks every
/// few seconds sees a short one.
const OVERLOAD_SHOWN_MS: u64 = 5_000;

/// Most spots that wait for a radio. The oldest go first.
const MAX_TO_RADIO: usize = 200;

impl BandLink {
    /// Show these on the radio they were heard with.
    pub fn show(&self, spots: &[Spot]) {
        if let Some(waiting) = &self.to_radio {
            let mut waiting = waiting.lock();
            waiting.extend(spots.iter().map(|spot| Shown {
                call: spot.callsign.clone(),
                khz: spot.frequency_khz,
                wpm: spot.wpm,
            }));
            let extra = waiting.len().saturating_sub(MAX_TO_RADIO);
            waiting.drain(..extra);
        }
    }
}

/// An open connection, whatever is at the other end.
enum Reader {
    Stream(StreamClient),
    Radio(Box<RadioClient>),
    Dongle(Dongle),
    Receiver(Box<Receiver>),
}

/// A dongle on the centre of its band. Its samples carry no numbers, so a
/// break shows only when the connection ends.
struct Dongle {
    rtl: RtlTcp,
    /// The tuner settings it was last given.
    hf: RtlHf,
    center_hz: u32,
    rate: u32,
    sent: u64,
}

impl Dongle {
    fn open(addr: SocketAddr, band: &BandLink, hf: RtlHf) -> Result<Self, String> {
        let (khz, _) = band.spec.slice_khz.ok_or("the dongle has no frequency")?;
        let center_hz = (khz * 1000.0).round() as u32;
        let mut rtl = RtlTcp::connect(&addr.to_string(), center_hz, band.rtl_rate)?;
        rtl.apply_hf(&hf)?;
        Ok(Self {
            rtl,
            hf,
            center_hz,
            rate: band.rtl_rate,
            sent: 0,
        })
    }

    fn next_block(&mut self, state: &AppState) -> Result<Block, String> {
        let hf = state.rtl_hf.lock().clone();
        if hf != self.hf {
            self.rtl.apply_hf(&hf)?;
            self.hf = hf;
        }
        // A twentieth of a second.
        let (i, q) = self.rtl.read_iq((self.rate / 20).max(1) as usize)?;
        let start_sample = self.sent;
        self.sent += i.len() as u64;
        Ok(Block {
            epoch: 0,
            start_sample,
            center_hz: Some(f64::from(self.center_hz)),
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Iq,
            values: i.into_iter().zip(q).flat_map(|(i, q)| [i, q]).collect(),
        })
    }
}

impl Reader {
    fn open(state: &AppState, band: &BandLink) -> Result<Self, String> {
        match &band.spec.source {
            Source::Stream(addr) => Self::stream(*addr),
            Source::Named(name) => Self::stream(address_of(name)?),
            Source::Radio(radio) => RadioClient::connect(radio).map(Box::new).map(Self::Radio),
            Source::Dongle(addr) => {
                Dongle::open(*addr, band, state.rtl_hf.lock().clone()).map(Self::Dongle)
            }
            #[cfg(feature = "soapy")]
            Source::Receiver(receiver) => {
                let slice = band.spec.slice_khz.ok_or("the receiver has no frequency")?;
                Receiver::soapy(receiver, slice)
                    .map(Box::new)
                    .map(Self::Receiver)
            }
            #[cfg(not(feature = "soapy"))]
            Source::Receiver(_) => Err("this build has no SoapySDR".into()),
            Source::Kiwi(kiwi) => {
                let (khz, _) = band.spec.slice_khz.ok_or("the receiver has no frequency")?;
                Receiver::kiwi(kiwi, khz).map(Box::new).map(Self::Receiver)
            }
        }
    }

    fn stream(addr: std::net::SocketAddr) -> Result<Self, String> {
        let request = StreamRequest::new("FathomCW", Payload::Iq);
        StreamClient::connect(addr, &request, Duration::from_secs(2))
            .map(Self::Stream)
            .map_err(|err| err.to_string())
    }

    fn sample_rate(&self) -> u32 {
        match self {
            Self::Stream(client) => client.agreement().sample_rate,
            Self::Radio(client) => client.sample_rate(),
            Self::Dongle(dongle) => dongle.rate,
            Self::Receiver(receiver) => receiver.rate(),
        }
    }

    /// The next block, or why there are no more.
    fn next(&mut self, state: &AppState, band: &BandLink) -> Result<Block, String> {
        let client = match self {
            Self::Stream(client) => client,
            Self::Radio(client) => {
                return client.next_block(&mut |_| band.to_radio.as_ref()?.lock().pop_front());
            }
            Self::Dongle(dongle) => return dongle.next_block(state),
            Self::Receiver(receiver) => return receiver.next_block(),
        };
        loop {
            match client.next_event() {
                Ok(Some(Event::Block(block))) => return Ok(block),
                // The blocks after a gap say how much is missing.
                Ok(Some(Event::Gap { .. })) => {}
                Ok(Some(Event::Ended(reason))) => return Err(reason),
                Ok(None) => return Err("the source closed the stream".to_owned()),
                Err(err) => return Err(err.to_string()),
            }
        }
    }
}

#[derive(Default)]
pub(super) struct BandStatus {
    /// `running`, `outside`, `reconnecting`, or `stopped`.
    pub state: &'static str,
    pub error: Option<String>,
    pub center_khz: Option<f64>,
    pub rate: Option<u32>,
    pub queue: Option<Arc<LiveQueue>>,
    pub last_block_ms: u64,
    /// When the receiver last said that it was overloaded.
    pub overloaded_ms: u64,
    pub spots: u64,
}

/// `radio_spots` shows what a radio's bands hear on that radio.
pub(super) fn band_links(
    specs: &[BandSpec],
    radio_spots: bool,
    rtl_rate: u32,
) -> Vec<Arc<BandLink>> {
    specs
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            Arc::new(BandLink {
                spec: spec.clone(),
                index,
                rtl_rate,
                ledger: Mutex::new(CopyLedger::default()),
                status: Mutex::new(BandStatus {
                    state: "reconnecting",
                    ..BandStatus::default()
                }),
                to_radio: (radio_spots && matches!(spec.source, Source::Radio(_)))
                    .then(Mutex::default),
            })
        })
        .collect()
}

/// Bins of a small picture's line.
const LINE_BINS: usize = 512;

/// One line of the small picture of a band that is not drawn in full: the
/// strongest of all lines in `update`, and of the bins that share a place.
pub(super) fn band_line(update: &fathom_core::MonitorUpdate, index: usize) -> Option<Value> {
    let bins = update.columns.iter().map(|column| column.db.len()).min()?;
    if bins == 0 {
        return None;
    }
    let group = bins.div_ceil(LINE_BINS);
    let mut levels = vec![0_u8; bins.div_ceil(group)];
    for column in &update.columns {
        for (level, part) in levels.iter_mut().zip(column.db.chunks(group)) {
            *level = part.iter().copied().fold(*level, u8::max);
        }
    }
    let low_hz = update.dial_khz * 1_000.0 + f64::from(update.freq_min_hz);
    let width = f64::from(update.bin_hz) * (levels.len() * group) as f64;
    Some(json!({
        "type": "band",
        "band": {
            "index": index,
            "lowHz": low_hz,
            "highHz": low_hz + width,
            "dbMin": update.db_min,
            "dbMax": update.db_max,
            "levels": levels,
        },
    }))
}

pub(super) fn spawn_streams(state: &Arc<AppState>) {
    for band in &state.bands {
        let (state, band) = (Arc::clone(state), Arc::clone(band));
        std::thread::spawn(move || {
            let mut delay = Duration::from_secs(1);
            loop {
                let (error, streamed) = run_session(&state, &band);
                // A receiver on the internet belongs to somebody, who may have
                // ended this. It is not asked again until the next start.
                if let Source::Kiwi(kiwi) = &band.spec.source {
                    if !kiwi.is_near() {
                        let error = format!("{error}. Start FathomCW again to connect again");
                        eprintln!("I/Q stream {}: {error}", band.spec.source);
                        set_band(&state, &band, "stopped", Some(error));
                        return;
                    }
                }
                if streamed {
                    delay = Duration::from_secs(1);
                }
                eprintln!(
                    "I/Q stream {}: {error}; retrying in {}s",
                    band.spec.source,
                    delay.as_secs()
                );
                set_band(&state, &band, "reconnecting", Some(error));
                std::thread::sleep(delay);
                delay = next_delay(delay);
            }
        });
    }
}

/// Read one connection until it ends. Returns why, and whether any I/Q came.
fn run_session(state: &AppState, band: &BandLink) -> (String, bool) {
    let mut client = match Reader::open(state, band) {
        Ok(client) => client,
        Err(err) => return (err, false),
    };
    let input_rate = client.sample_rate();
    let mut cut = match Band::new(&band.spec, input_rate) {
        Ok(cut) => cut,
        Err(err) => return (err, false),
    };
    let rate = cut.rate();
    println!(
        "I/Q stream {} at {} Hz, copying {rate} Hz",
        band.spec.source, input_rate
    );
    if let Reader::Radio(radio) = &client {
        println!("I/Q comes from {}", radio.device());
    }
    if let Reader::Receiver(receiver) = &client {
        println!("I/Q comes from {}", receiver.about());
    }
    // Every block says where it was heard, so nothing around a retune is in
    // doubt and none of it is skipped.
    let queue = Arc::new(live_queue(state, rate, true).with_settle_sec(0.0));
    {
        let mut status = band.status.lock();
        status.queue = Some(Arc::clone(&queue));
        status.rate = Some(rate);
    }
    if shown(state, band) {
        *state.live_queue.lock() = Some(Arc::clone(&queue));
    }
    let mut streamed = false;
    let error = std::thread::scope(|scope| {
        // Decoding runs beside the reader, so the socket is drained while a
        // rescan runs.
        scope.spawn(|| {
            let mut config = live_config(state, rate, true);
            config.workers = band_workers(state.decode_workers, state.bands.len());
            let mut monitor = Monitor::new(config);
            loop {
                match queue.take(Duration::from_secs(1)) {
                    Some(taken) => {
                        decode_live(state, &queue, &mut monitor, taken, true, Some(band));
                    }
                    None if queue.is_closed() => break,
                    None => {}
                }
            }
        });
        let error = loop {
            match client.next(state, band) {
                Ok(block) => {
                    streamed = true;
                    if block.clipped > 0 {
                        band.status.lock().overloaded_ms = unix_now_ms();
                    }
                    hear(state, band, &queue, cut.push(&block));
                }
                Err(why) => break why,
            }
        };
        queue.close();
        error
    });
    band.status.lock().queue = None;
    (error, streamed)
}

fn hear(state: &AppState, band: &BandLink, queue: &LiveQueue, heard: Cut) {
    match heard {
        Cut::Iq {
            center_khz,
            gap,
            lost,
            i,
            q,
        } => {
            if gap {
                queue.note_lost(lost);
            }
            queue.push_iq(
                Heard {
                    dial_khz: center_khz,
                    tune: current_tune(state, true),
                },
                &i,
                &q,
            );
            if shown(state, band) {
                *state.dial_khz.lock() = center_khz;
            }
            {
                let mut status = band.status.lock();
                status.center_khz = Some(center_khz);
                status.last_block_ms = unix_now_ms();
                if status.state == "running" {
                    return;
                }
            }
            set_band(state, band, "running", None);
        }
        Cut::Outside { stream_khz } => {
            band.status.lock().last_block_ms = unix_now_ms();
            note_sample(state);
            set_band(
                state,
                band,
                "outside",
                Some(format!(
                    "the stream is on {stream_khz:.1} kHz and does not cover this band"
                )),
            );
        }
        Cut::NoCenter => {
            band.status.lock().last_block_ms = unix_now_ms();
            note_sample(state);
            set_band(
                state,
                band,
                "outside",
                Some("the stream does not say what it is tuned to".into()),
            );
        }
        Cut::Stale => {}
    }
}

/// Whether the page draws this band.
pub(super) fn shown(state: &AppState, band: &BandLink) -> bool {
    state.shown_band.load(Ordering::Relaxed) == band.index
}

/// Draw this band on the page from now on. It changes nothing that is copied
/// or sent. False when there is no such band.
pub(super) fn show_band(state: &AppState, index: usize) -> bool {
    let Some(band) = state.bands.get(index) else {
        return false;
    };
    state.shown_band.store(index, Ordering::Relaxed);
    let (queue, center) = {
        let status = band.status.lock();
        (status.queue.clone(), status.center_khz)
    };
    *state.live_queue.lock() = queue;
    if let Some(khz) = center {
        *state.dial_khz.lock() = khz;
    }
    *state.iq_imbalance.lock() = None;
    true
}

/// Decoder threads for each of `bands` when `asked` are wanted in all. Each
/// band has at least one.
pub(super) fn band_workers(asked: usize, bands: usize) -> usize {
    let all = if asked > 0 {
        asked
    } else {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .saturating_sub(1)
    };
    (all / bands.max(1)).max(1)
}

/// Record one band's state, and the listener's: running while any band is.
fn set_band(state: &AppState, band: &BandLink, now: &'static str, error: Option<String>) {
    {
        let mut status = band.status.lock();
        status.state = now;
        status.error = error;
    }
    let (mut any, mut waits) = (false, false);
    let mut first_error = None;
    for band in &state.bands {
        let status = band.status.lock();
        // A band waiting for its frequency still has a working stream.
        any |= !matches!(status.state, "reconnecting" | "stopped");
        waits |= status.state == "reconnecting";
        if first_error.is_none() {
            first_error.clone_from(&status.error);
        }
    }
    set_input(
        state,
        STREAM_SOURCE,
        match (any, waits) {
            (true, _) => "running",
            (false, true) => "reconnecting",
            (false, false) => "idle",
        },
        first_error,
    );
}

/// `bands` in `/api/health`: one entry per I/Q stream, with what it costs.
pub(super) fn bands_value(state: &AppState) -> Value {
    let now = unix_now_ms();
    state
        .bands
        .iter()
        .map(|band| {
            let status = band.status.lock();
            let quiet = now.saturating_sub(status.last_block_ms) >= STALL_MS;
            json!({
                "address": band.spec.source.to_string(),
                "sliceKhz": band.spec.slice_khz.map(|(center, _)| center),
                "shown": shown(state, band),
                "state": if status.state == "running" && quiet { "stalled" } else { status.state },
                "error": status.error,
                "centerKhz": status.center_khz,
                "band": status.center_khz.map(telnet::band_of),
                "sampleRate": status.rate,
                "overloaded": now.saturating_sub(status.overloaded_ms) < OVERLOAD_SHOWN_MS,
                "spots": status.spots,
                "decoder": status.queue.as_deref().map(queue_value),
            })
        })
        .collect()
}
