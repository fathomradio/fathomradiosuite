//! The same telnet spot port the Linux listener has, inside the desktop app.
//!
//! Contest loggers and spot aggregators connect to `127.0.0.1:7300` as they
//! would to any local skimmer. The page decodes; it hands its confirmed spots here, and
//! [`SpotGate`] keeps each station to one line per ten minutes. `SKIMMER/QSY`
//! from the logger turns the radio through the same CAT thread as a click,
//! with the same pitch and sideband offset the page uses for click-to-tune.
//!
//! Settings → Station changes the address (for example `0.0.0.0:7300` to
//! serve another computer on the LAN) and the login password; both live in
//! `spots.toml` with the spotter call. `FATHOM_TELNET` still wins for the
//! address when it is set.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use fathom_client::StationAt;
use fathom_core::{format_cluster_spot_now, is_plausible_callsign, Spot, Tune};
use fathom_telnet::{SpotGate, SpotHistory, TelnetIdentity};
use fathomcw_rig::CatWatch;
use parking_lot::Mutex;
use tokio::sync::broadcast;

pub const DEFAULT_ADDR: &str = "127.0.0.1:7300";

pub struct SpotDesk {
    /// Where the port listens, and its login password. Saved in `spots.toml`.
    addr: Mutex<String>,
    password: Mutex<Option<String>>,
    /// `FATHOM_TELNET` was set, so the address comes from there, not the page.
    env_addr: bool,
    identity: TelnetIdentity,
    qsy_tx: std::sync::mpsc::Sender<fathom_telnet::QsyRequest>,
    port_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    spotter: Arc<Mutex<String>>,
    history: Arc<Mutex<SpotHistory>>,
    lines: broadcast::Sender<String>,
    gate: Mutex<SpotGate>,
    ready: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
    error: Arc<Mutex<Option<String>>>,
    sent: AtomicU64,
    /// Confirmed spots not sent again: the station went out in the last ten minutes.
    repeats: AtomicU64,
    /// The page's live decode counters, for `SKIMMER/SETT` and diagnostics.
    decode: Mutex<Option<DecodeStats>>,
    stats: Arc<Mutex<Vec<(String, String)>>>,
    file: PathBuf,
    /// Pitch, sideband and dial reference from the page, for `SKIMMER/QSY`.
    tune: Arc<Mutex<TuneChoice>>,
    /// Transverter offset and calibration from the page.
    map: Arc<Mutex<DialMap>>,
    /// PSK Reporter uploads. Off until the operator turns them on.
    pub psk: fathomcw_pskreporter::PskReporter,
    /// Confirmed spots for the suite station bus, when a station runs.
    pub station: fathomcw_station::StationSpots,
    /// `SKIMMER/STATUS` colors and `SKIMMER/STOP` from a logger.
    logger: Arc<fathom_telnet::LoggerDesk>,
}

#[derive(serde::Serialize)]
pub struct LoggerMark {
    pub call: String,
    pub khz: f64,
    pub code: String,
}

#[derive(serde::Serialize)]
pub struct LoggerState {
    pub stopped: bool,
    pub marks: Vec<LoggerMark>,
}

/// What the radio's dial means on the air: a transverter offset, then a
/// reference error in parts per million. The page keeps the same numbers
/// (web/src/dial-map.ts); loggers see and send on-air frequencies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DialMap {
    pub transverter_khz: f64,
    pub ppm: f64,
}

impl DialMap {
    fn scale(&self) -> f64 {
        1.0 + self.ppm / 1_000_000.0
    }

    pub fn air_hz(&self, radio_hz: f64) -> f64 {
        (radio_hz + self.transverter_khz * 1000.0) * self.scale()
    }

    pub fn radio_hz(&self, air_hz: f64) -> f64 {
        air_hz / self.scale() - self.transverter_khz * 1000.0
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotStatus {
    pub listening: bool,
    pub address: String,
    pub clients: usize,
    pub call: String,
    pub sent: u64,
    pub error: Option<String>,
    /// A logger sent `SKIMMER/STOP`; spots wait for `SKIMMER/START`.
    pub stopped: bool,
    pub password_set: bool,
    /// The address is fixed by `FATHOM_TELNET` and can't be changed here.
    pub address_locked: bool,
}

impl SpotDesk {
    /// Opens the port on the Tauri runtime and starts the CAT bridge thread.
    pub fn start(file: PathBuf, watch: CatWatch, station: impl Into<StationAt>) -> Self {
        let saved = read_settings(&file);
        let env = std::env::var("FATHOM_TELNET")
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty());
        let env_addr = env.is_some();
        let addr = env
            .or_else(|| saved.address.clone().filter(|a| !a.is_empty()))
            .unwrap_or_else(|| DEFAULT_ADDR.to_string());
        let (lines, _) = broadcast::channel::<String>(256);
        let spotter = Arc::new(Mutex::new(saved.call.clone()));
        let logger = Arc::new(fathom_telnet::LoggerDesk::new());
        let dial_khz = Arc::new(Mutex::new(0.0));
        let stats = Arc::new(Mutex::new(Vec::new()));
        let (qsy_tx, qsy_rx) = std::sync::mpsc::channel::<fathom_telnet::QsyRequest>();
        let identity = TelnetIdentity {
            spotter: Arc::clone(&spotter),
            version: env!("CARGO_PKG_VERSION").into(),
            password: None,
            grid: String::new(),
            qth: String::new(),
            dial_khz: Arc::clone(&dial_khz),
            logger: Arc::clone(&logger),
            stats: Arc::clone(&stats),
        };
        let desk = Self {
            addr: Mutex::new(addr),
            password: Mutex::new(saved.password.clone().filter(|p| !p.is_empty())),
            env_addr,
            identity,
            qsy_tx,
            port_task: Mutex::new(None),
            spotter,
            history: Arc::new(Mutex::new(SpotHistory::new())),
            lines,
            gate: Mutex::new(SpotGate::new()),
            ready: Arc::new(AtomicBool::new(false)),
            clients: Arc::new(AtomicUsize::new(0)),
            error: Arc::new(Mutex::new(None)),
            sent: AtomicU64::new(0),
            repeats: AtomicU64::new(0),
            decode: Mutex::new(None),
            stats,
            file,
            tune: Arc::new(Mutex::new(TuneChoice::default())),
            map: Arc::new(Mutex::new(DialMap::default())),
            psk: fathomcw_pskreporter::PskReporter::start(concat!(
                "Fathom ",
                env!("CARGO_PKG_VERSION")
            )),
            station: fathomcw_station::StationSpots::following(station),
            logger,
        };
        let bridge_tune = Arc::clone(&desk.tune);
        let bridge_map = Arc::clone(&desk.map);
        std::thread::Builder::new()
            .name("fathom-spot-cat".into())
            .spawn(move || cat_bridge(watch, qsy_rx, dial_khz, bridge_tune, bridge_map))
            .ok();
        desk.open_port();
        desk
    }

    /// (Re)opens the port on the current address and password. Loggers that
    /// are already logged in stay connected; new logins use the new settings.
    fn open_port(&self) {
        if let Some(old) = self.port_task.lock().take() {
            old.abort();
        }
        self.ready.store(false, Ordering::Relaxed);
        *self.error.lock() = None;
        let addr = self.addr.lock().clone();
        let mut identity = self.identity.clone();
        identity.password = self.password.lock().clone();
        let lines = self.lines.clone();
        let history = Arc::clone(&self.history);
        let ready = Arc::clone(&self.ready);
        let clients = Arc::clone(&self.clients);
        let error = Arc::clone(&self.error);
        let qsy = self.qsy_tx.clone();
        let task = tauri::async_runtime::spawn(async move {
            // The old port closes as its task is dropped; give it a moment.
            let mut last = String::new();
            for _ in 0..20 {
                let result = fathom_telnet::serve(
                    addr.clone(),
                    lines.clone(),
                    Arc::clone(&history),
                    identity.clone(),
                    Arc::clone(&ready),
                    Arc::clone(&clients),
                    Some(qsy.clone()),
                )
                .await;
                ready.store(false, Ordering::Relaxed);
                match result {
                    Ok(()) => return,
                    Err(err) => last = err,
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            *error.lock() = Some(last);
        });
        *self.port_task.lock() = Some(task);
    }

    /// Saves a new address (`127.0.0.1:7300`, or `0.0.0.0:7300` for the LAN)
    /// and password, and reopens the port on them. `None` keeps the password;
    /// an empty one removes it.
    pub fn set_port(&self, address: &str, password: Option<&str>) -> Result<SpotStatus, String> {
        let address = address.trim();
        let current = self.password.lock().clone().unwrap_or_default();
        let password = password.map_or(current.as_str(), str::trim).to_string();
        if !self.env_addr {
            address.parse::<std::net::SocketAddr>().map_err(|_| {
                format!("{address} is not an address and port, like 127.0.0.1:7300")
            })?;
        }
        if password
            .chars()
            .any(|ch| ch == '"' || ch == '\\' || ch.is_control())
        {
            return Err("The password can't contain quotes, backslashes or line breaks".into());
        }
        let mut saved = read_settings(&self.file);
        if !self.env_addr {
            saved.address = Some(address.to_string());
            *self.addr.lock() = address.to_string();
        }
        saved.password = Some(password.clone());
        write_settings(&self.file, &saved)?;
        *self.password.lock() = (!password.is_empty()).then_some(password);
        self.open_port();
        Ok(self.status())
    }

    pub fn status(&self) -> SpotStatus {
        SpotStatus {
            listening: self.ready.load(Ordering::Relaxed),
            address: self.addr.lock().clone(),
            clients: self.clients.load(Ordering::Relaxed),
            call: self.spotter.lock().clone(),
            sent: self.sent.load(Ordering::Relaxed),
            error: self.error.lock().clone(),
            stopped: self.logger.stopped(),
            password_set: self.password.lock().is_some(),
            address_locked: self.env_addr,
        }
    }

    /// Colors a logger sent with `SKIMMER/STATUS`, for the page to show.
    pub fn logger(&self) -> LoggerState {
        LoggerState {
            stopped: self.logger.stopped(),
            marks: self
                .logger
                .marks()
                .into_iter()
                .map(|mark| LoggerMark {
                    call: mark.call,
                    khz: mark.khz,
                    code: mark.code,
                })
                .collect(),
        }
    }

    pub fn set_call(&self, call: &str) -> Result<SpotStatus, String> {
        let call = call.trim().to_ascii_uppercase();
        if !call.is_empty() && !is_plausible_callsign(&call) {
            return Err(format!("{call} does not look like a callsign"));
        }
        let mut saved = read_settings(&self.file);
        saved.call = call.clone();
        write_settings(&self.file, &saved)?;
        *self.spotter.lock() = call;
        Ok(self.status())
    }

    /// The page's pitch, sideband and dial reference, "auto" kept as is so a
    /// QSY resolves it from the radio's mode at that moment.
    pub fn set_tune(&self, tune: TuneChoice, map: DialMap) -> Result<(), String> {
        tune.resolve(None)?;
        *self.tune.lock() = tune;
        *self.map.lock() = map;
        Ok(())
    }

    /// Tell every logger the operator clicked `call` at `khz`, the way CW
    /// Skimmer does, so the logger can put the call in its entry window.
    pub fn announce_click(&self, call: &str, khz: f64) -> usize {
        self.lines
            .send(fathom_telnet::click_line(call, khz))
            .unwrap_or(0)
    }

    /// Sends what the gate lets through. Returns how many lines went out.
    pub fn publish(&self, spots: &[Spot]) -> usize {
        // A logger on the spot port must not show them either.
        if self.station.contest().unassisted {
            return 0;
        }
        let now = SystemTime::now();
        let spotter = self.spotter.lock().clone();
        let mut gate = self.gate.lock();
        let mut count = 0;
        let mut fresh = Vec::new();
        for spot in spots {
            if !gate.admit(spot, now) {
                if spot.confirmed {
                    self.repeats.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
            fresh.push(spot.clone());
            let line = format_cluster_spot_now(&spotter, spot);
            self.history.lock().push(line.clone());
            // No client is fine: the history replays it on login.
            let _ = self.lines.send(line);
            count += 1;
        }
        self.sent.fetch_add(count as u64, Ordering::Relaxed);
        if count > 0 {
            log::info!("sent {count} spot(s) to the spot port");
        }
        // Does nothing unless PSK Reporter is turned on.
        self.psk.offer(&fresh);
        // Loopback only; dropped when no station is running.
        self.station.offer(&fresh);
        self.refresh_stats();
        count
    }

    /// The page's decode counters, a few times a minute.
    pub fn set_decode_stats(&self, stats: DecodeStats) {
        *self.decode.lock() = Some(stats);
        self.refresh_stats();
    }

    pub fn counters(&self) -> SpotCounters {
        SpotCounters {
            sent: self.sent.load(Ordering::Relaxed),
            repeats: self.repeats.load(Ordering::Relaxed),
            decode: self.decode.lock().clone(),
        }
    }

    fn refresh_stats(&self) {
        *self.stats.lock() = self.counters().sett_lines();
    }
}

/// What the page's live decoder is doing, sent by the page.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeStats {
    /// Channels the decoder follows, open or not.
    pub heard: u32,
    /// Channels above the live squelch, shown in the copy pane.
    pub shown: u32,
    /// Characters printed in the copy pane since the input started.
    pub chars: u64,
    /// Spots decoded that are still waiting for enough copies to be sent.
    pub unconfirmed: u64,
    /// Input level, dB below full scale (RMS).
    pub level_dbfs: Option<f64>,
    pub squelch_db: f64,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotCounters {
    pub sent: u64,
    pub repeats: u64,
    pub decode: Option<DecodeStats>,
}

impl SpotCounters {
    /// `Key=Value` pairs added to `SKIMMER/SETT`.
    pub fn sett_lines(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("SpotsSent".to_string(), self.sent.to_string()),
            ("SpotsRepeated".to_string(), self.repeats.to_string()),
        ];
        if let Some(decode) = &self.decode {
            out.push(("SpotsUnconfirmed".into(), decode.unconfirmed.to_string()));
            out.push(("Channels".into(), decode.heard.to_string()));
            out.push(("ChannelsShown".into(), decode.shown.to_string()));
            out.push(("Characters".into(), decode.chars.to_string()));
            out.push(("SquelchDb".into(), format!("{:.0}", decode.squelch_db)));
            if let Some(level) = decode.level_dbfs {
                out.push(("AudioDbfs".into(), format!("{level:.1}")));
            }
        }
        out
    }
}

/// The page's tune settings as labels. "auto" sideband follows the radio's
/// mode; "auto" dial reference follows the sideband in use.
#[derive(Clone, Debug, PartialEq)]
pub struct TuneChoice {
    pub pitch_hz: f64,
    pub sideband: String,
    pub dial_reference: String,
}

impl Default for TuneChoice {
    fn default() -> Self {
        Self {
            pitch_hz: 600.0,
            sideband: "auto".into(),
            dial_reference: "auto".into(),
        }
    }
}

impl TuneChoice {
    /// The tune for a radio in `mode`.
    pub fn resolve(&self, mode: Option<&str>) -> Result<Tune, String> {
        Tune::for_radio(self.pitch_hz, &self.sideband, &self.dial_reference, mode)
    }
}

pub use fathomcw_rig::{QsyDone, QsyRadio, BAND_MEMORY_SETTLE};

/// Where a QSY puts the radio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum QsyTarget {
    /// A station's frequency on the air, put on the sidetone.
    Station(f64),
    /// A dial as is, in any mode (a band button's band memory).
    Dial(f64),
}

impl QsyTarget {
    #[must_use]
    pub fn hz(self) -> f64 {
        match self {
            Self::Station(hz) | Self::Dial(hz) => hz,
        }
    }

    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Station(_) => "station",
            Self::Dial(_) => "dial",
        }
    }
}

/// Puts a station at `station_hz` (radio frequency) on the sidetone, with
/// the dial rule for the radio's mode read before and after the move.
pub fn qsy_radio(
    radio: &impl QsyRadio,
    choice: &TuneChoice,
    station_hz: f64,
    settle: Duration,
) -> Result<QsyDone, String> {
    qsy_to(radio, choice, QsyTarget::Station(station_hz), settle)
}

/// Moves the radio to `target`. A dial is set as is; a station gets the
/// dial rule for the radio's mode, read before and after the move.
pub fn qsy_to(
    radio: &impl QsyRadio,
    choice: &TuneChoice,
    target: QsyTarget,
    settle: Duration,
) -> Result<QsyDone, String> {
    fathomcw_rig::qsy_radio(
        radio,
        |mode| match target {
            QsyTarget::Dial(hz) => Ok(hz),
            QsyTarget::Station(hz) => Ok(choice.resolve(mode)?.qsy_hz(hz)),
        },
        settle,
    )
}

/// Keeps `SKIMMER/SETT` on the radio's dial and turns the radio for `SKIMMER/QSY`.
fn cat_bridge(
    watch: CatWatch,
    qsy: std::sync::mpsc::Receiver<fathom_telnet::QsyRequest>,
    dial_khz: Arc<Mutex<f64>>,
    tune: Arc<Mutex<TuneChoice>>,
    map: Arc<Mutex<DialMap>>,
) {
    loop {
        match qsy.recv_timeout(Duration::from_secs(1)) {
            // The logger sends the station's frequency. The radio gets the dial
            // that puts it on the sidetone, the same as a click on the waterfall.
            Ok((hz, reply)) => {
                let choice = tune.lock().clone();
                let station = map.lock().radio_hz(hz);
                let result = qsy_radio(&watch, &choice, station, BAND_MEMORY_SETTLE);
                match &result {
                    Ok(done) => log::info!(
                        "SKIMMER/QSY {:.1} kHz: dial {:.0} Hz, mode {}",
                        hz / 1000.0,
                        done.dial_hz,
                        done.mode.as_deref().unwrap_or("unknown")
                    ),
                    Err(err) => log::warn!("SKIMMER/QSY {:.1} kHz failed: {err}", hz / 1000.0),
                }
                let _ = reply.send(result.map(|done| done.note()));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if let Some(hz) = watch.snapshot().frequency_hz {
            *dial_khz.lock() = map.lock().air_hz(hz) / 1000.0;
        }
    }
}

/// `spots.toml`: the spotter call, and the port's address and password.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpotFile {
    pub call: String,
    pub address: Option<String>,
    pub password: Option<String>,
}

pub fn read_settings(path: &Path) -> SpotFile {
    let mut out = SpotFile::default();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim().to_string();
        match key.trim() {
            "call" => out.call = value.to_ascii_uppercase(),
            "address" => out.address = Some(value),
            "password" => out.password = Some(value),
            _ => {}
        }
    }
    out
}

pub fn write_settings(path: &Path, file: &SpotFile) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("{}: {err}", parent.display()))?;
        }
    }
    let clean = |text: &str| -> String {
        text.chars()
            .filter(|ch| *ch != '"' && *ch != '\\' && !ch.is_control())
            .collect()
    };
    let call: String = file
        .call
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '/')
        .collect();
    let mut text = format!("call = \"{call}\"\n");
    if let Some(address) = &file.address {
        text.push_str(&format!("address = \"{}\"\n", clean(address)));
    }
    if let Some(password) = &file.password {
        text.push_str(&format!("password = \"{}\"\n", clean(password)));
    }
    std::fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_the_file() {
        let dir = std::env::temp_dir().join(format!("fathom-spots-{}", std::process::id()));
        let file = dir.join("spots.toml");
        let saved = SpotFile {
            call: "K1ABC".into(),
            address: Some("0.0.0.0:7301".into()),
            password: Some("s3cret word".into()),
        };
        write_settings(&file, &saved).unwrap();
        assert_eq!(read_settings(&file), saved);
        // An old file with only the call still reads.
        std::fs::write(&file, "call = \"w1amxy\"\n").unwrap();
        assert_eq!(read_settings(&file).call, "W1AMXY");
        assert_eq!(read_settings(&file).address, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `SKIMMER/QSY 14025.0` lands the station on the sidetone, like a click.
    #[test]
    fn dial_map_round_trips_a_transverter_and_calibration() {
        let map = DialMap {
            transverter_khz: 116_000.0,
            ppm: -1.5,
        };
        let air = map.air_hz(28_050_000.0);
        assert!((air - 144_049_783.9).abs() < 1.0, "{air}");
        assert!((map.radio_hz(air) - 28_050_000.0).abs() < 1e-3);
        let qsy = Tune::cw_audio().qsy_hz(map.radio_hz(144_050_000.0));
        assert!((qsy - 28_050_216.1).abs() < 1.0, "{qsy}");
        assert_eq!(DialMap::default().air_hz(14_025_000.0), 14_025_000.0);
    }

    fn choice(pitch_hz: f64, sideband: &str, dial: &str) -> TuneChoice {
        TuneChoice {
            pitch_hz,
            sideband: sideband.into(),
            dial_reference: dial.into(),
        }
    }

    /// A radio that answers modes from a script and records each dial set.
    struct FakeRadio {
        modes: std::cell::RefCell<Vec<Option<&'static str>>>,
        dials: std::cell::RefCell<Vec<f64>>,
    }

    impl FakeRadio {
        fn new(modes: &[Option<&'static str>]) -> Self {
            Self {
                modes: std::cell::RefCell::new(modes.iter().rev().copied().collect()),
                dials: std::cell::RefCell::new(Vec::new()),
            }
        }
    }

    impl QsyRadio for FakeRadio {
        fn mode_now(&self) -> Option<String> {
            self.modes.borrow_mut().pop().flatten().map(str::to_string)
        }
        fn set_dial(&self, hz: f64) -> Result<(), String> {
            self.dials.borrow_mut().push(hz);
            Ok(())
        }
    }

    #[test]
    fn logger_qsy_uses_the_pitch_and_sideband() {
        let qsy = |c: &TuneChoice, mode: &'static str, hz: f64| {
            let radio = FakeRadio::new(&[Some(mode), Some(mode)]);
            qsy_radio(&radio, c, hz, Duration::ZERO).unwrap().dial_hz
        };
        assert_eq!(
            qsy(&choice(600.0, "cw", "carrier"), "CW", 14_025_000.0),
            14_025_000.0
        );
        assert_eq!(
            qsy(&choice(600.0, "usb", "suppressed"), "USB", 14_025_000.0),
            14_024_400.0
        );
        assert_eq!(
            qsy(&choice(700.0, "lsb", "suppressed"), "LSB", 7_025_000.0),
            7_025_700.0
        );
        // Sideband fixed to CW with the dial on auto is a carrier dial, even
        // with the radio in LSB.
        assert_eq!(
            qsy(&choice(600.0, "cw", "auto"), "LSB", 7_020_000.0),
            7_020_000.0
        );
        // Both on auto follow the radio's mode.
        assert_eq!(
            qsy(&choice(600.0, "auto", "auto"), "LSB", 7_020_000.0),
            7_020_600.0
        );
        assert_eq!(
            qsy(&choice(600.0, "auto", "auto"), "CW", 7_020_000.0),
            7_020_000.0
        );
    }

    #[test]
    fn sett_lists_the_spot_and_decode_counters() {
        let mut counters = SpotCounters {
            sent: 0,
            repeats: 1,
            decode: None,
        };
        assert_eq!(counters.sett_lines().len(), 2);
        counters.decode = Some(DecodeStats {
            heard: 18,
            shown: 0,
            chars: 0,
            unconfirmed: 12,
            level_dbfs: Some(-31.24),
            squelch_db: 3.0,
        });
        let lines = counters.sett_lines();
        assert!(lines.contains(&("Channels".into(), "18".into())));
        assert!(lines.contains(&("ChannelsShown".into(), "0".into())));
        assert!(lines.contains(&("AudioDbfs".into(), "-31.2".into())));
        assert!(lines.contains(&("SpotsUnconfirmed".into(), "12".into())));
    }

    #[test]
    fn a_band_button_dial_is_set_as_is_whatever_the_mode() {
        // On 40 m in USB; the 20 m band memory is the CW dial 14053.615.
        let radio = FakeRadio::new(&[Some("USB"), Some("CW")]);
        let target = QsyTarget::Dial(14_053_615.0);
        let done = qsy_to(
            &radio,
            &choice(700.0, "auto", "auto"),
            target,
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(*radio.dials.borrow(), vec![14_053_615.0]);
        assert_eq!(done.dial_hz, 14_053_615.0);
        assert_eq!(done.note().as_deref(), Some("radio in CW"));
    }

    #[test]
    fn a_band_memory_mode_change_resets_the_dial_and_is_reported() {
        // CW on 20 m; the radio's 40 m memory is LSB.
        let radio = FakeRadio::new(&[Some("CW"), Some("LSB")]);
        let done = qsy_radio(
            &radio,
            &choice(600.0, "auto", "auto"),
            7_030_000.0,
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(*radio.dials.borrow(), vec![7_030_000.0, 7_030_600.0]);
        assert_eq!(done.dial_hz, 7_030_600.0);
        assert_eq!(done.note().as_deref(), Some("radio in LSB"));
        // With the sideband fixed to CW the dial rule is the same: one set only.
        let radio = FakeRadio::new(&[Some("CW"), Some("LSB")]);
        let done = qsy_radio(
            &radio,
            &choice(600.0, "cw", "auto"),
            7_030_000.0,
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(*radio.dials.borrow(), vec![7_030_000.0]);
        assert_eq!(done.note().as_deref(), Some("radio in LSB"));
        // No mode at all: one set and no note.
        let radio = FakeRadio::new(&[None, None]);
        let done = qsy_radio(&radio, &TuneChoice::default(), 7_030_000.0, Duration::ZERO).unwrap();
        assert_eq!(done.note(), None);
        assert_eq!(*radio.dials.borrow(), vec![7_030_000.0]);
    }

    fn heard(call: &str, khz: f64) -> Spot {
        Spot {
            callsign: call.into(),
            frequency_khz: khz,
            rf_hz: khz * 1000.0,
            frequency_hz: 600.0,
            wpm: 24.0,
            snr_db: 20.0,
            time_utc: "1200".into(),
            text: format!("CQ CQ DE {call} {call} K"),
            confirmed: true,
            copies: 2,
            copies_needed: 2,
            in_master: true,
            stale: false,
            quality: fathom_core::SkimQuality::default(),
        }
    }

    fn nowhere() -> std::net::SocketAddr {
        "127.0.0.1:9".parse().unwrap()
    }

    /// A logger logs in, gets one line per station, and can read SKIMMER/SETT.
    #[test]
    fn logger_gets_each_confirmed_station_once() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpStream;

        let dir = std::env::temp_dir().join(format!("fathom-desk-{}", std::process::id()));
        std::env::set_var("FATHOM_TELNET", "127.0.0.1:57391");
        let desk = SpotDesk::start(dir.join("spots.toml"), CatWatch::start(None), nowhere());
        desk.set_call("k1abc").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !desk.status().listening {
            assert!(
                std::time::Instant::now() < deadline,
                "port never opened: {:?}",
                desk.status().error
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut socket = TcpStream::connect("127.0.0.1:57391").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        socket.write_all(b"W1AMXY\r\n").unwrap();
        let read_until = |reader: &mut BufReader<TcpStream>, needle: &str| -> String {
            let mut seen = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    panic!("closed before {needle:?}; got {seen:?}");
                }
                seen.push_str(&line);
                if line.contains(needle) {
                    return seen;
                }
            }
        };
        read_until(&mut reader, "Fathom >");
        while desk.status().clients == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let spots = vec![heard("W2AXYZ", 7025.3), heard("N3AQQQ", 7031.0)];
        assert_eq!(desk.publish(&spots), 2);
        assert_eq!(desk.publish(&spots), 0, "rescans must not repeat a station");
        let got = read_until(&mut reader, "N3AQQQ");
        assert!(got.contains("DX de K1ABC-#:"), "{got}");
        assert!(got.contains("W2AXYZ"), "{got}");
        socket.write_all(b"SKIMMER/SETT\r\n").unwrap();
        let sett = read_until(&mut reader, "CQOnly");
        assert!(sett.contains("Callsign=K1ABC"), "{sett}");
        assert_eq!(desk.status().sent, 2);

        // With FATHOM_TELNET set the address is locked, but a password still applies.
        assert!(desk.status().address_locked);
        let status = desk.set_port("0.0.0.0:1", Some("letmein")).unwrap();
        assert_eq!(status.address, "127.0.0.1:57391");
        assert!(status.password_set);
        let wait_open = |desk: &SpotDesk| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !desk.status().listening {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{:?}",
                    desk.status().error
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait_open(&desk);
        let login = |port: u16, password: Option<&str>| -> String {
            let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            // The prompts end without a line break, so send the answers together.
            let answers = match password {
                Some(password) => format!("W1AMXY\r\n{password}\r\n"),
                None => "W1AMXY\r\n".to_string(),
            };
            socket.write_all(answers.as_bytes()).unwrap();
            read_until(&mut reader, "Fathom >")
        };
        assert!(login(57391, Some("letmein")).contains("W1AMXY de FATHOM"));

        // Without it, the page moves the port and the old one closes.
        std::env::remove_var("FATHOM_TELNET");
        let other = dir.join("other.toml");
        let moved = SpotDesk::start(other.clone(), CatWatch::start(None), nowhere());
        wait_open(&moved);
        assert_eq!(moved.status().address, DEFAULT_ADDR);
        moved.set_port("127.0.0.1:57393", None).unwrap();
        wait_open(&moved);
        assert!(login(57393, None).contains("W1AMXY de FATHOM"));
        assert_eq!(
            read_settings(&other).address.as_deref(),
            Some("127.0.0.1:57393")
        );
        assert!(moved.set_port("not an address", None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
