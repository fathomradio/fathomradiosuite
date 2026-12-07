//! The same telnet spot port the Linux listener has, inside the desktop app.
//!
//! N1MM+, DXLab, Logger32 or an RBN Aggregator connect to `127.0.0.1:7300`
//! like any skimmer. The page decodes; it hands its confirmed spots here, and
//! [`SpotGate`] keeps each station to one line per ten minutes. `SKIMMER/QSY`
//! from the logger turns the radio through the same CAT thread as a click,
//! with the same pitch and sideband offset the page uses for click-to-tune.
//!
//! `FATHOM_TELNET` changes the address (for example `0.0.0.0:7300` to serve
//! another computer on the LAN). The spotter call lives in `spots.toml`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use fathom_core::{format_cluster_spot, is_plausible_callsign, BandSource, Spot, Tune};
use fathom_rig::CatWatch;
use fathom_telnet::{SpotGate, SpotHistory, TelnetIdentity};
use parking_lot::Mutex;
use tokio::sync::broadcast;

pub const DEFAULT_ADDR: &str = "127.0.0.1:7300";

pub struct SpotDesk {
    addr: String,
    spotter: Arc<Mutex<String>>,
    history: Arc<Mutex<SpotHistory>>,
    lines: broadcast::Sender<String>,
    gate: Mutex<SpotGate>,
    ready: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
    error: Arc<Mutex<Option<String>>>,
    sent: AtomicU64,
    file: PathBuf,
    /// Pitch, sideband and dial reference from the page, for `SKIMMER/QSY`.
    tune: Arc<Mutex<Tune>>,
    /// Transverter offset and calibration from the page.
    map: Arc<Mutex<DialMap>>,
    /// PSK Reporter uploads. Off until the operator turns them on.
    pub psk: fathom_pskreporter::PskReporter,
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
}

impl SpotDesk {
    /// Opens the port on the Tauri runtime and starts the CAT bridge thread.
    pub fn start(file: PathBuf, watch: CatWatch) -> Self {
        let addr = std::env::var("FATHOM_TELNET")
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| DEFAULT_ADDR.to_string());
        let call = read_call(&file).unwrap_or_default();
        let (lines, _) = broadcast::channel::<String>(256);
        let desk = Self {
            addr: addr.clone(),
            spotter: Arc::new(Mutex::new(call)),
            history: Arc::new(Mutex::new(SpotHistory::new())),
            lines,
            gate: Mutex::new(SpotGate::new()),
            ready: Arc::new(AtomicBool::new(false)),
            clients: Arc::new(AtomicUsize::new(0)),
            error: Arc::new(Mutex::new(None)),
            sent: AtomicU64::new(0),
            file,
            tune: Arc::new(Mutex::new(Tune::cw_audio())),
            map: Arc::new(Mutex::new(DialMap::default())),
            psk: fathom_pskreporter::PskReporter::start(concat!("Fathom ", env!("CARGO_PKG_VERSION"))),
            logger: Arc::new(fathom_telnet::LoggerDesk::new()),
        };
        let dial_khz = Arc::new(Mutex::new(0.0));
        let (qsy_tx, qsy_rx) = std::sync::mpsc::channel::<f64>();
        let bridge_dial = Arc::clone(&dial_khz);
        let bridge_tune = Arc::clone(&desk.tune);
        let bridge_map = Arc::clone(&desk.map);
        std::thread::Builder::new()
            .name("fathom-spot-cat".into())
            .spawn(move || cat_bridge(watch, qsy_rx, bridge_dial, bridge_tune, bridge_map))
            .ok();
        let identity = TelnetIdentity {
            spotter: Arc::clone(&desk.spotter),
            version: env!("CARGO_PKG_VERSION").into(),
            password: None,
            grid: String::new(),
            qth: String::new(),
            dial_khz,
            logger: Arc::clone(&desk.logger),
        };
        let lines = desk.lines.clone();
        let history = Arc::clone(&desk.history);
        let ready = Arc::clone(&desk.ready);
        let clients = Arc::clone(&desk.clients);
        let error = Arc::clone(&desk.error);
        tauri::async_runtime::spawn(async move {
            let result = fathom_telnet::serve(
                addr,
                lines,
                history,
                identity,
                Arc::clone(&ready),
                clients,
                Some(qsy_tx),
            )
            .await;
            ready.store(false, Ordering::Relaxed);
            if let Err(err) = result {
                *error.lock() = Some(err);
            }
        });
        desk
    }

    pub fn status(&self) -> SpotStatus {
        SpotStatus {
            listening: self.ready.load(Ordering::Relaxed),
            address: self.addr.clone(),
            clients: self.clients.load(Ordering::Relaxed),
            call: self.spotter.lock().clone(),
            sent: self.sent.load(Ordering::Relaxed),
            error: self.error.lock().clone(),
            stopped: self.logger.stopped(),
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
        write_call(&self.file, &call)?;
        *self.spotter.lock() = call;
        Ok(self.status())
    }

    /// The page's pitch, sideband and dial reference. A CAT radio is a dial.
    pub fn set_tune(&self, mut tune: Tune, map: DialMap) {
        tune.source = BandSource::Audio;
        *self.tune.lock() = tune;
        *self.map.lock() = map;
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
        let now = SystemTime::now();
        let spotter = self.spotter.lock().clone();
        let mut gate = self.gate.lock();
        let mut count = 0;
        let mut fresh = Vec::new();
        for spot in spots {
            if !gate.admit(spot, now) {
                continue;
            }
            fresh.push(spot.clone());
            let line = format_cluster_spot(&spotter, spot);
            self.history.lock().push(line.clone());
            // No client is fine: the history replays it on login.
            let _ = self.lines.send(line);
            count += 1;
        }
        self.sent.fetch_add(count as u64, Ordering::Relaxed);
        // Does nothing unless PSK Reporter is turned on.
        self.psk.offer(&fresh);
        count
    }
}

/// Keeps `SKIMMER/SETT` on the radio's dial and turns the radio for `SKIMMER/QSY`.
fn cat_bridge(
    watch: CatWatch,
    qsy: std::sync::mpsc::Receiver<f64>,
    dial_khz: Arc<Mutex<f64>>,
    tune: Arc<Mutex<Tune>>,
    map: Arc<Mutex<DialMap>>,
) {
    loop {
        match qsy.recv_timeout(Duration::from_secs(1)) {
            // The logger sends the station's frequency. The radio gets the dial
            // that puts it on the sidetone, the same as a click on the waterfall.
            Ok(hz) => {
                let dial = qsy_dial(&tune.lock(), map.lock().radio_hz(hz));
                let _ = watch.qsy(dial);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if let Some(hz) = watch.snapshot().frequency_hz {
            *dial_khz.lock() = map.lock().air_hz(hz) / 1000.0;
        }
    }
}

/// Dial for a station at `station_hz`. A carrier-dial radio gets the station
/// itself; USB or LSB dials are moved off by the pitch.
fn qsy_dial(tune: &Tune, station_hz: f64) -> f64 {
    let mut tune = *tune;
    tune.source = BandSource::Audio;
    tune.qsy_hz(station_hz)
}

pub fn read_call(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        (key.trim() == "call").then(|| value.trim().trim_matches('"').trim().to_ascii_uppercase())
    })
}

pub fn write_call(path: &Path, call: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("{}: {err}", parent.display()))?;
        }
    }
    let clean: String = call
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '/')
        .collect();
    std::fs::write(path, format!("call = \"{clean}\"\n"))
        .map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_round_trips_through_the_file() {
        let dir = std::env::temp_dir().join(format!("fathom-spots-{}", std::process::id()));
        let file = dir.join("spots.toml");
        write_call(&file, "K1ABC").unwrap();
        assert_eq!(read_call(&file).as_deref(), Some("K1ABC"));
        write_call(&file, "").unwrap();
        assert_eq!(read_call(&file).as_deref(), Some(""));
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
        let qsy = qsy_dial(&Tune::cw_audio(), map.radio_hz(144_050_000.0));
        assert!((qsy - 28_050_216.1).abs() < 1.0, "{qsy}");
        assert_eq!(DialMap::default().air_hz(14_025_000.0), 14_025_000.0);
    }

    #[test]
    fn logger_qsy_uses_the_pitch_and_sideband() {
        let cw = Tune::from_labels(600.0, "CW", "carrier", false).unwrap();
        assert_eq!(qsy_dial(&cw, 14_025_000.0), 14_025_000.0);
        let usb = Tune::from_labels(600.0, "USB", "suppressed", false).unwrap();
        assert_eq!(qsy_dial(&usb, 14_025_000.0), 14_024_400.0);
        let lsb = Tune::from_labels(700.0, "LSB", "suppressed", false).unwrap();
        assert_eq!(qsy_dial(&lsb, 7_025_000.0), 7_025_700.0);
        // An IQ setting from the page still means a CAT dial here.
        let iq = Tune::from_labels(600.0, "USB", "suppressed", true).unwrap();
        assert_eq!(qsy_dial(&iq, 14_025_000.0), 14_024_400.0);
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
            quality: fathom_core::SkimQuality::default(),
        }
    }

    /// A logger logs in, gets one line per station, and can read SKIMMER/SETT.
    #[test]
    fn logger_gets_each_confirmed_station_once() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpStream;

        let dir = std::env::temp_dir().join(format!("fathom-desk-{}", std::process::id()));
        std::env::set_var("FATHOM_TELNET", "127.0.0.1:57391");
        let desk = SpotDesk::start(dir.join("spots.toml"), CatWatch::start(None));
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
        socket.write_all(b"W1AW\r\n").unwrap();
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
        let _ = std::fs::remove_dir_all(dir);
    }
}
