//! Local telnet spot port for contest loggers and spot aggregators.
//!
//! The session speaks the prompt, `DX de` columns, and `SKIMMER/SETT` reply
//! that those programs expect from a local skimmer. It never opens a connection
//! of its own.

use parking_lot::Mutex;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_core::{parse_skimmer_spot, SkimQuality};
use socket2::{SockRef, TcpKeepalive};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

const PROMPT_CALL: &str = "Please enter your callsign:";
const PROMPT_PASSWORD: &str = "Please enter your password:";

/// Who this port says it is. Nothing here is sent off the machine.
#[derive(Clone, Debug)]
pub struct TelnetIdentity {
    /// Shared so the desktop app can change the call without restarting the port.
    pub spotter: Arc<Mutex<String>>,
    pub version: String,
    pub password: Option<String>,
    pub grid: String,
    pub qth: String,
    /// Shared with the listener so SKIMMER/SETT follows the VFO.
    pub dial_khz: Arc<Mutex<f64>>,
    /// What loggers told this port: `SKIMMER/STATUS` colors and `SKIMMER/STOP`.
    pub logger: Arc<LoggerDesk>,
    /// Extra `Key=Value` lines for `SKIMMER/SETT`: decode and spot counters.
    pub stats: Arc<Mutex<Vec<(String, String)>>>,
}

/// A logger's color for a call, from `SKIMMER/STATUS <call> <kHz> <code>`.
/// Standard skimmer codes: `DUPE` worked on this band, `NEWCTY` an all-time new
/// country, `BNDCTY` a new country on this band, `NOTCFM` worked but not
/// confirmed. Any other code clears the call.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusMark {
    pub call: String,
    pub khz: f64,
    pub code: String,
    pub at: SystemTime,
}

/// Marks are dropped after this long, and the list is capped.
pub const MARK_MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);
pub const MARK_MAX_COUNT: usize = 5_000;
const MARK_CODES: [&str; 4] = ["DUPE", "NEWCTY", "BNDCTY", "NOTCFM"];

/// State a logger sets over the spot port, shared by every session.
#[derive(Debug, Default)]
pub struct LoggerDesk {
    marks: Mutex<Vec<StatusMark>>,
    stopped: AtomicBool,
}

impl LoggerDesk {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records (or, for an unknown code, clears) a logger's color for a call.
    pub fn mark(&self, call: &str, khz: f64, code: &str, at: SystemTime) {
        let call = fathom_core::base_call(&call.trim().to_ascii_uppercase()).to_string();
        let code = code.trim().to_ascii_uppercase();
        let mut marks = self.marks.lock();
        marks.retain(|mark| mark.call != call);
        let cutoff = at.checked_sub(MARK_MAX_AGE).unwrap_or(UNIX_EPOCH);
        marks.retain(|mark| mark.at >= cutoff);
        if !call.is_empty() && MARK_CODES.contains(&code.as_str()) {
            marks.push(StatusMark {
                call,
                khz,
                code,
                at,
            });
        }
        if marks.len() > MARK_MAX_COUNT {
            let extra = marks.len() - MARK_MAX_COUNT;
            marks.drain(0..extra);
        }
    }

    #[must_use]
    pub fn marks(&self) -> Vec<StatusMark> {
        let cutoff = SystemTime::now()
            .checked_sub(MARK_MAX_AGE)
            .unwrap_or(UNIX_EPOCH);
        self.marks
            .lock()
            .iter()
            .filter(|mark| mark.at >= cutoff)
            .cloned()
            .collect()
    }

    /// `SKIMMER/STOP` holds spots back from every client until `SKIMMER/START`.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn set_stopped(&self, stopped: bool) {
        self.stopped.store(stopped, Ordering::Relaxed);
    }
}

/// How long a telnet spot is kept, and how many.
pub const HISTORY_MAX_AGE: Duration = Duration::from_secs(30 * 60);
pub const HISTORY_MAX_COUNT: usize = 500;
/// The whole log is not dumped on login. A short tail is enough
/// for a client that connects a moment late; `SH/DX` still reads the capped log.
pub const LOGIN_REPLAY: usize = 10;

#[derive(Clone, Debug)]
struct SpotEntry {
    at: SystemTime,
    line: String,
}

/// Cluster lines kept for `SH/DX` and a short login replay.
#[derive(Clone, Debug, Default)]
pub struct SpotHistory {
    entries: Vec<SpotEntry>,
}

impl SpotHistory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, line: String) {
        self.push_at(line, SystemTime::now());
    }

    pub fn push_at(&mut self, line: String, at: SystemTime) {
        self.entries.push(SpotEntry { at, line });
        self.prune(SystemTime::now());
    }

    pub fn prune(&mut self, now: SystemTime) {
        let cutoff = now.checked_sub(HISTORY_MAX_AGE).unwrap_or(UNIX_EPOCH);
        self.entries.retain(|entry| entry.at >= cutoff);
        if self.entries.len() > HISTORY_MAX_COUNT {
            let extra = self.entries.len() - HISTORY_MAX_COUNT;
            self.entries.drain(0..extra);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.line.clone())
            .collect()
    }

    /// The few newest spots a new login should see.
    #[must_use]
    pub fn replay(&self) -> Vec<String> {
        let lines = self.lines();
        let start = lines.len().saturating_sub(LOGIN_REPLAY);
        lines[start..].to_vec()
    }
}

#[derive(Clone, Debug)]
struct ClientFilter {
    qualities: Vec<SkimQuality>,
    cq_only: bool,
    band: Option<String>,
    freq_min: Option<f64>,
    freq_max: Option<f64>,
    /// `*` matches any run, `?` matches one character. Compared to the call.
    call_pattern: Option<String>,
    wpm_min: Option<i32>,
    wpm_max: Option<i32>,
}

impl Default for ClientFilter {
    fn default() -> Self {
        Self {
            qualities: vec![SkimQuality::Valid, SkimQuality::Qsy],
            cq_only: false,
            band: None,
            freq_min: None,
            freq_max: None,
            call_pattern: None,
            wpm_min: None,
            wpm_max: None,
        }
    }
}

/// A logger's `SKIMMER/QSY`: the station's frequency in hertz, and where the
/// tuner sends back whether the radio moved. The logger is answered only
/// once it has, so it is never told "QSY" for a radio that is not there.
/// `Ok(Some(note))` adds a note to the reply, such as the radio's mode.
pub type QsyRequest = (f64, std::sync::mpsc::Sender<Result<Option<String>, String>>);

/// How long a QSY may take before the logger is told it is still pending.
const QSY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

async fn qsy_outcome(qsy: Option<&std::sync::mpsc::Sender<QsyRequest>>, khz: f64) -> String {
    let Some(tx) = qsy else {
        return "QSY ignored: no radio connected".to_string();
    };
    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
    if tx.send((khz * 1000.0, reply_tx)).is_err() {
        return "QSY ignored: no radio connected".to_string();
    }
    let outcome = tokio::task::spawn_blocking(move || reply_rx.recv_timeout(QSY_WAIT)).await;
    // The frequency asked for, to the hertz, so the logger can see it was
    // taken as sent.
    match outcome {
        Ok(Ok(Ok(None))) => format!("QSY {khz:.3}"),
        Ok(Ok(Ok(Some(note)))) => format!("QSY {khz:.3} ({note})"),
        Ok(Ok(Err(err))) => format!("QSY ignored: {err}"),
        _ => format!("QSY {khz:.3} pending: the radio has not answered yet"),
    }
}

pub async fn serve(
    addr: String,
    spots: broadcast::Sender<String>,
    history: Arc<Mutex<SpotHistory>>,
    identity: TelnetIdentity,
    ready: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
    qsy: Option<std::sync::mpsc::Sender<QsyRequest>>,
) -> Result<(), String> {
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|err| format!("telnet {addr}: {err}"))?;
    ready.store(true, Ordering::Relaxed);
    let identity = Arc::new(identity);
    loop {
        let (socket, _) = listener.accept().await.map_err(|err| err.to_string())?;
        let spots = spots.subscribe();
        let identity = Arc::clone(&identity);
        let history = Arc::clone(&history);
        let clients = Arc::clone(&clients);
        let qsy = qsy.clone();
        tokio::spawn(async move {
            clients.fetch_add(1, Ordering::Relaxed);
            let _ = session(socket, spots, history, &identity, qsy).await;
            clients.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

async fn session(
    socket: TcpStream,
    mut spots: broadcast::Receiver<String>,
    history: Arc<Mutex<SpotHistory>>,
    identity: &TelnetIdentity,
    qsy: Option<std::sync::mpsc::Sender<QsyRequest>>,
) -> io::Result<()> {
    let _ = arm_keepalive(&socket);
    let (read, mut write) = socket.into_split();
    let mut read = tokio::io::BufReader::new(read);
    let banner = format!(
        "Welcome to the Fathom telnet cluster port!\r\nFathom {}  spotter {}\r\n{PROMPT_CALL} ",
        identity.version,
        fathom_core::spotter_id(&identity.spotter.lock())
    );
    write.write_all(banner.as_bytes()).await?;
    write.flush().await?;
    let Some(call) = next_line(&mut read).await? else {
        return Ok(());
    };
    let call = call.to_ascii_uppercase();
    if !login_call_ok(&call) {
        write.write_all(b"Callsign not recognized.\r\n").await?;
        return Ok(());
    }
    if let Some(expected) = &identity.password {
        write
            .write_all(format!("{PROMPT_PASSWORD} ").as_bytes())
            .await?;
        write.flush().await?;
        let Some(got) = next_line(&mut read).await? else {
            return Ok(());
        };
        if got != *expected {
            write.write_all(b"Password not recognized.\r\n").await?;
            return Ok(());
        }
    }
    let hello = format!("{call} de FATHOM {} Fathom >\r\n", utc_stamp());
    write.write_all(hello.as_bytes()).await?;
    let mut filter = ClientFilter::default();
    // The receiver was subscribed at connect, so a spot sent during the login
    // is both in this replay and still queued on it. Each replayed line is
    // skipped once when it comes through live.
    let mut replayed: Vec<String> = Vec::new();
    {
        let backlog = history.lock().replay();
        for line in backlog.iter().filter(|line| filter.allows(line)) {
            write.write_all(line.as_bytes()).await?;
            write.write_all(b"\r\n").await?;
        }
        replayed.extend(backlog);
    }
    write.flush().await?;
    loop {
        tokio::select! {
            incoming = next_line(&mut read) => {
                let Some(text) = incoming? else { break };
                match command(&text) {
                    Command::Bye => {
                        write.write_all(b"73\r\n").await?;
                        break;
                    }
                    Command::Show(limit) => {
                        let backlog = history.lock().lines();
                        let matched: Vec<_> = backlog.iter().filter(|line| filter.allows(line)).collect();
                        let start = matched.len().saturating_sub(limit);
                        for line in &matched[start..] {
                            write.write_all(line.as_bytes()).await?;
                            write.write_all(b"\r\n").await?;
                        }
                        write.write_all(format!("{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Quality(next) => {
                        filter.qualities = next;
                        write.write_all(format!("SKIMMERQUALITY {}\r\n{call} de FATHOM {} Fathom >\r\n", filter.label(), utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::CqOnly(on) => {
                        filter.cq_only = on;
                        let which = if on { "CQ" } else { "ALL" };
                        write.write_all(format!("filter {which}\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Sett => {
                        write.write_all(sett_reply(identity).as_bytes()).await?;
                        write.write_all(format!("{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Qsy(khz) => {
                        let reply = if !(khz.is_finite() && khz >= 30.0) {
                            "QSY ignored: not a frequency".to_string()
                        } else {
                            qsy_outcome(qsy.as_ref(), khz).await
                        };
                        write.write_all(format!("{reply}\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Help => {
                        write.write_all(format!("{HELP_TEXT}{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Accepted(what) => {
                        write.write_all(format!("{what}: OK\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::NoFilter => {
                        filter = ClientFilter::default();
                        write.write_all(format!("SET/NOFILTER\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Band(band) => {
                        filter.band = Some(band.clone());
                        write.write_all(format!("filter BAND {band}\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Freq(lo, hi) => {
                        filter.freq_min = Some(lo.min(hi));
                        filter.freq_max = Some(lo.max(hi));
                        write.write_all(format!("filter FREQ {lo:.1} {hi:.1}\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::CallPat(pattern) => {
                        filter.call_pattern = Some(pattern.clone());
                        write.write_all(format!("filter CALL {pattern}\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Wpm(lo, hi) => {
                        filter.wpm_min = Some(lo.min(hi));
                        filter.wpm_max = Some(lo.max(hi));
                        write.write_all(format!("filter WPM {lo} {hi}\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Status(who, khz, code) => {
                        identity.logger.mark(&who, khz, &code, SystemTime::now());
                        write.write_all(format!("{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Run(on) => {
                        identity.logger.set_stopped(!on);
                        write.write_all(format!("{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::SoftRock(what) => {
                        write.write_all(format!("{what} ignored: Fathom has no SoftRock input\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                    Command::Ignore => {}
                    Command::Unknown => {
                        write.write_all(format!("Unknown command\r\n{call} de FATHOM {} Fathom >\r\n", utc_stamp()).as_bytes()).await?;
                        write.flush().await?;
                    }
                }
            }
            spot = spots.recv() => {
                match spot {
                    Ok(text) => {
                        if let Some(at) = replayed.iter().position(|line| *line == text) {
                            replayed.swap_remove(at);
                            continue;
                        }
                        if is_announcement(&text) || (!identity.logger.stopped() && filter.allows(&text)) {
                            write.write_all(text.as_bytes()).await?;
                            write.write_all(b"\r\n").await?;
                            write.flush().await?;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(
                            dropped = skipped,
                            client = %call,
                            "telnet client lagged; spots were dropped"
                        );
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
    Ok(())
}

/// TCP keepalives so a quiet logger is not dropped by a NAT.
fn arm_keepalive(stream: &TcpStream) -> io::Result<()> {
    let sock = SockRef::from(stream);
    sock.set_keepalive(true)?;
    let keepalive = TcpKeepalive::new()
        .with_time(Duration::from_secs(30))
        .with_interval(Duration::from_secs(10));
    sock.set_tcp_keepalive(&keepalive)
}

/// A callsign, optionally with a cluster SSID (`W1AMXY-1`). Loggers that
/// share one skimmer (a logger next to a spot aggregator, or two loggers on
/// an SO2R station) log in with `-1`, `-2`, ... so each session is distinct.
fn login_call_ok(call: &str) -> bool {
    let bare = match call.rsplit_once('-') {
        Some((head, ssid))
            if !ssid.is_empty() && ssid.len() <= 2 && ssid.bytes().all(|b| b.is_ascii_digit()) =>
        {
            head
        }
        _ => call,
    };
    fathom_core::is_plausible_callsign(fathom_core::base_call(bare))
}

/// What `HELP` lists.
const HELP_TEXT: &str = "Fathom understands:\r\n\
  SH/DX [n]                     last n spots (default 10)\r\n\
  SET/SKIMMERQUALITY VALID,QSY,BUSTED,UNIQUE\r\n\
  SET/FILTER CQ | ALL | BAND b | FREQ lo hi | CALL pat | WPM lo hi\r\n\
  SET/NOFILTER, UNSET/FILTER    clear every filter\r\n\
  SKIMMER/SETT                  station settings\r\n\
  SKIMMER/QSY kHz               tune the radio\r\n\
  SKIMMER/STATUS call kHz code  logger status marks\r\n\
  SKIMMER/STOP, SKIMMER/START   hold or resume spots\r\n\
  BYE                           log out\r\n\
Other SET/ and UNSET/ commands are accepted and ignored.\r\n";

fn sett_reply(identity: &TelnetIdentity) -> String {
    let spotter = identity.spotter.lock().clone();
    let call = spotter.split('-').next().unwrap_or(spotter.as_str()).trim();
    let dial = *identity.dial_khz.lock();
    let mut reply = format!(
        "Callsign={call}\r\nGrid={grid}\r\nQTH={qth}\r\nSoft=Fathom\r\nVersion={version}\r\nSpotter={spotter}\r\nDial={dial:.1}\r\nBand={band}\r\nCQOnly=0\r\n",
        grid = identity.grid,
        qth = identity.qth,
        version = identity.version,
        spotter = fathom_core::spotter_id(&spotter),
        band = band_of(dial),
    );
    for (key, value) in identity.stats.lock().iter() {
        let clean = |text: &str| -> String {
            text.chars()
                .filter(|ch| !ch.is_control() && *ch != '=')
                .collect()
        };
        reply.push_str(&format!("{}={}\r\n", clean(key), clean(value)));
    }
    reply
}

#[must_use]
pub fn band_of(khz: f64) -> &'static str {
    fathom_core::band_name(khz).unwrap_or("CW")
}

/// The skimmer line sent to every client when the operator clicks a call.
/// Loggers read it to put the call in their entry window (`call` empty for a
/// click on an empty part of the band).
#[must_use]
pub fn click_line(call: &str, khz: f64) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_secs())
        .unwrap_or(0);
    click_line_at(call, khz, &fathom_core::hhmm_from_unix(secs))
}

fn click_line_at(call: &str, khz: f64, hhmm: &str) -> String {
    let call: String = call
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '/')
        .take(16)
        .collect();
    format!("To ALL de SKIMMER <{hhmm}Z> : Clicked on \"{call}\" at {khz:.1}")
}

/// Announcements go to every client, whatever spot filter it set.
fn is_announcement(line: &str) -> bool {
    line.starts_with("To ALL de ")
}

fn utc_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hh = tod / 3_600;
    let mm = (tod % 3_600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hh:02}{mm:02}Z")
}

/// Howard Hinnant's civil_from_days, days since 1970-01-01.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = (if month <= 2 { y + 1 } else { y }) as i32;
    (year, month, day)
}

#[derive(Debug)]
enum Command {
    Bye,
    Show(usize),
    Quality(Vec<SkimQuality>),
    CqOnly(bool),
    Sett,
    Qsy(f64),
    /// `SKIMMER/STATUS <call> <kHz> <code>`.
    Status(String, f64, String),
    /// `SKIMMER/START` (true) or `SKIMMER/STOP` (false).
    Run(bool),
    /// `SKIMMER/AUDIOIF` or `SKIMMER/LO_FREQ`, which need a SoftRock.
    SoftRock(&'static str),
    NoFilter,
    Band(String),
    Freq(f64, f64),
    CallPat(String),
    Wpm(i32, i32),
    Help,
    /// A cluster `SET/` or `UNSET/` command Fathom has no use for
    /// (`SET/NAME`, `SET/QTH`, `SET/QRA`, ...). Loggers send these at login;
    /// a real cluster acknowledges them, so Fathom does too.
    Accepted(String),
    Ignore,
    Unknown,
}

fn command(text: &str) -> Command {
    let text = text.trim();
    if text.is_empty() {
        return Command::Ignore;
    }
    let upper = text.to_ascii_uppercase();
    if matches!(upper.as_str(), "BYE" | "QUIT" | "EXIT") {
        return Command::Bye;
    }
    if upper.starts_with("SH/DX") || upper.starts_with("SHOW/DX") {
        let n = upper
            .split_whitespace()
            .nth(1)
            .and_then(|word| word.parse().ok())
            .unwrap_or(10);
        return Command::Show(n.clamp(1, 100));
    }
    if upper.starts_with("SET/SKIMMERQUALITY")
        || upper.starts_with("SKIMMER/QUALITY")
        || upper.starts_with("SKIMMERQUALITY")
        || upper.starts_with("SET DX EXTENSION")
    {
        return Command::Quality(parse_qualities(&upper));
    }
    if upper == "SET/NOFILTER" || upper.starts_with("UNSET/FILTER") || upper == "CLEAR/SPOTS" {
        return Command::NoFilter;
    }
    if matches!(upper.as_str(), "HELP" | "H" | "?" | "SH/HELP") || upper.starts_with("HELP ") {
        return Command::Help;
    }
    if upper.starts_with("SET/FILTER") {
        let mut words = upper.split_whitespace();
        let _ = words.next();
        return match words.next().unwrap_or("ALL") {
            "CQ" => Command::CqOnly(true),
            "ALL" => Command::CqOnly(false),
            "BAND" => Command::Band(words.next().unwrap_or("").to_string()),
            "FREQ" => {
                let lo = words
                    .next()
                    .and_then(|word| word.parse().ok())
                    .unwrap_or(0.0);
                let hi = words
                    .next()
                    .and_then(|word| word.parse().ok())
                    .unwrap_or(lo);
                Command::Freq(lo, hi)
            }
            "CALL" => Command::CallPat(words.next().unwrap_or("*").to_string()),
            "WPM" => {
                let lo = words.next().and_then(|word| word.parse().ok()).unwrap_or(0);
                let hi = words
                    .next()
                    .and_then(|word| word.parse().ok())
                    .unwrap_or(999);
                Command::Wpm(lo, hi)
            }
            _ => Command::Unknown,
        };
    }
    if upper.starts_with("SKIMMER/SETT") || upper == "SETT" {
        return Command::Sett;
    }
    if let Some(rest) = upper.strip_prefix("SKIMMER/STATUS") {
        let mut words = rest.split_whitespace();
        let who = words.next().unwrap_or("").to_string();
        let khz = words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
        let code = words.next().unwrap_or("").to_string();
        return if who.is_empty() {
            Command::Unknown
        } else {
            Command::Status(who, khz, code)
        };
    }
    match upper.as_str() {
        "SKIMMER/START" => return Command::Run(true),
        "SKIMMER/STOP" => return Command::Run(false),
        _ => {}
    }
    if upper.starts_with("SKIMMER/AUDIOIF") {
        return Command::SoftRock("AUDIOIF");
    }
    if upper.starts_with("SKIMMER/LO_FREQ") {
        return Command::SoftRock("LO_FREQ");
    }
    if let Some(rest) = upper.strip_prefix("SKIMMER/QSY") {
        let khz = rest.trim().parse().unwrap_or(0.0);
        return Command::Qsy(khz);
    }
    if upper.starts_with("SET/") || upper.starts_with("UNSET/") {
        let what = upper.split_whitespace().next().unwrap_or("SET").to_string();
        return Command::Accepted(what);
    }
    Command::Unknown
}

fn call_match(pattern: &str, call: &str) -> bool {
    fn rec(pattern: &[u8], call: &[u8]) -> bool {
        match (pattern.first(), call.first()) {
            (None, None) => true,
            (Some(b'*'), _) => {
                rec(&pattern[1..], call) || (!call.is_empty() && rec(pattern, &call[1..]))
            }
            (Some(b'?'), Some(_)) => rec(&pattern[1..], &call[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => rec(&pattern[1..], &call[1..]),
            _ => false,
        }
    }
    rec(pattern.as_bytes(), call.as_bytes())
}

fn parse_qualities(upper: &str) -> Vec<SkimQuality> {
    let arg = upper
        .split_once(|ch: char| ch.is_whitespace())
        .map(|(_, rest)| rest.trim())
        .unwrap_or("");
    if arg.is_empty() || arg == "ALL" || arg.contains("EXTENSION") {
        return vec![SkimQuality::Valid, SkimQuality::Busted, SkimQuality::Qsy];
    }
    let mut out = Vec::new();
    for word in arg.split(|ch: char| ch == ',' || ch.is_whitespace()) {
        if let Some(quality) = SkimQuality::parse(word) {
            if !out.contains(&quality) {
                out.push(quality);
            }
        }
    }
    if out.is_empty() {
        ClientFilter::default().qualities
    } else {
        out
    }
}

impl ClientFilter {
    fn allows(&self, line: &str) -> bool {
        let Some(spot) = parse_skimmer_spot(line) else {
            return false;
        };
        if self.cq_only && spot.activity != "CQ" {
            return false;
        }
        if let Some(band) = &self.band {
            if !band.eq_ignore_ascii_case(band_of(spot.frequency_khz)) {
                return false;
            }
        }
        if let Some(min) = self.freq_min {
            if spot.frequency_khz < min {
                return false;
            }
        }
        if let Some(max) = self.freq_max {
            if spot.frequency_khz > max {
                return false;
            }
        }
        if let Some(pattern) = &self.call_pattern {
            if !call_match(pattern, &spot.call) {
                return false;
            }
        }
        if let Some(min) = self.wpm_min {
            if spot.wpm < min {
                return false;
            }
        }
        if let Some(max) = self.wpm_max {
            if spot.wpm > max {
                return false;
            }
        }
        self.qualities.contains(&spot.quality)
    }

    fn label(&self) -> String {
        if self.qualities.len() == 3 {
            return "ALL".into();
        }
        self.qualities
            .iter()
            .map(|quality| quality.label())
            .collect::<Vec<_>>()
            .join(",")
    }
}

const MAX_LINE: usize = 4096;

/// Read one line, swallowing telnet IAC negotiation so a callsign stays text.
/// A client that never sends a newline cannot grow this buffer past [`MAX_LINE`].
async fn next_line<R: AsyncReadExt + Unpin>(read: &mut R) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut overflow = false;
    let mut byte = [0_u8; 1];
    loop {
        let n = read.read(&mut byte).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if byte[0] == 255 {
            if read.read(&mut byte).await? == 0 {
                break;
            }
            match byte[0] {
                255 => buf.push(255),
                250 => {
                    let mut prev = 0_u8;
                    loop {
                        if read.read(&mut byte).await? == 0 {
                            break;
                        }
                        if prev == 255 && byte[0] == 240 {
                            break;
                        }
                        prev = byte[0];
                    }
                }
                251..=254 => {
                    let _ = read.read(&mut byte).await?;
                }
                _ => {}
            }
            continue;
        }
        if byte[0] == b'\n' {
            break;
        }
        if byte[0] != b'\r' {
            if buf.len() < MAX_LINE {
                buf.push(byte[0]);
            } else {
                overflow = true;
            }
        }
    }
    if overflow {
        return Ok(Some(String::new()));
    }
    Ok(Some(String::from_utf8_lossy(&buf).trim().to_string()))
}

/// How long a station stays quiet on the port after it was spotted.
pub const RESPOT_AFTER: Duration = Duration::from_secs(10 * 60);
/// Two spots of one call this close together are the same station.
pub const SAME_STATION_KHZ: f64 = 1.0;

/// Lowest and highest spot frequency worth sending to a logger. Below the
/// 2200 m band the dial was not a dial (a garbled CAT reply, or no radio);
/// the top leaves room for microwave transverters.
pub const SPOT_MIN_KHZ: f64 = 30.0;
pub const SPOT_MAX_KHZ: f64 = 300_000_000.0;

/// True when `khz` can be a real station's frequency.
#[must_use]
pub fn plausible_spot_khz(khz: f64) -> bool {
    khz.is_finite() && (SPOT_MIN_KHZ..=SPOT_MAX_KHZ).contains(&khz)
}

/// Lets each confirmed station through once per [`RESPOT_AFTER`], and only
/// while it is being heard: a spot marked stale is never news.
///
/// The live decoder reports every station it still hears on each rescan, so a
/// logger would otherwise see the same call every second. A station that moves
/// more than [`SAME_STATION_KHZ`] is a new spot.
#[derive(Clone, Debug, Default)]
pub struct SpotGate {
    sent: Vec<(String, f64, SystemTime)>,
}

impl SpotGate {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// True when this spot should go out now. Records it if so.
    pub fn admit(&mut self, spot: &fathom_core::Spot, now: SystemTime) -> bool {
        if !spot.confirmed || spot.stale || spot.callsign.trim().is_empty() {
            return false;
        }
        if !plausible_spot_khz(spot.frequency_khz) {
            return false;
        }
        self.sent.retain(|(_, _, at)| {
            now.duration_since(*at)
                .map(|age| age < RESPOT_AFTER)
                .unwrap_or(true)
        });
        let call = spot.callsign.trim().to_ascii_uppercase();
        let khz = spot.frequency_khz;
        let seen = self
            .sent
            .iter()
            .any(|(c, k, _)| *c == call && (k - khz).abs() <= SAME_STATION_KHZ);
        if seen {
            return false;
        }
        self.sent.push((call, khz, now));
        true
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.sent.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn click_announcement_matches_the_skimmer_format() {
        assert_eq!(
            click_line_at("ti8/dl1amxt", 14012.94, "2014"),
            "To ALL de SKIMMER <2014Z> : Clicked on \"TI8/DL1AMXT\" at 14012.9"
        );
        assert_eq!(
            click_line_at("K1\"AMXT", 7030.0, "0000"),
            "To ALL de SKIMMER <0000Z> : Clicked on \"K1AMXT\" at 7030.0"
        );
        assert!(is_announcement(&click_line("K1AMXT", 7030.0)));
        assert!(!ClientFilter::default().allows(&click_line("K1AMXT", 7030.0)));
    }

    use super::*;
    use fathom_core::{format_cluster_spot, SkimQuality, Spot};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::time::{timeout, Duration};

    fn identity() -> TelnetIdentity {
        TelnetIdentity {
            spotter: Arc::new(Mutex::new("N0CALL".into())),
            version: "0.1.0".into(),
            password: None,
            grid: "FN31".into(),
            qth: "local".into(),
            dial_khz: Arc::new(Mutex::new(7000.0)),
            logger: Arc::new(LoggerDesk::new()),
            stats: Arc::new(Mutex::new(vec![("SpotsSent".into(), "3".into())])),
        }
    }

    fn spot(call: &str, text: &str, quality: SkimQuality) -> String {
        format_cluster_spot(
            "N0CALL",
            &Spot {
                callsign: call.into(),
                frequency_khz: 7000.4,
                rf_hz: 7_000_400.0,
                frequency_hz: 400.0,
                wpm: 18.0,
                snr_db: 24.0,
                time_utc: "1730".into(),
                text: text.into(),
                confirmed: true,
                copies: 2,
                copies_needed: 2,
                in_master: false,
                stale: false,
                quality,
            },
        )
    }

    async fn gather_until<R: tokio::io::AsyncReadExt + Unpin>(
        read: &mut R,
        needle: &str,
    ) -> String {
        let mut buf = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            let text = String::from_utf8_lossy(&buf);
            if text.contains(needle) {
                return text.into_owned();
            }
            if read.read(&mut byte).await.unwrap() == 0 {
                return text.into_owned();
            }
            buf.push(byte[0]);
        }
    }

    async fn read_prompt_and_call(
        addr: std::net::SocketAddr,
        call: &str,
    ) -> (
        BufReader<tokio::net::tcp::OwnedReadHalf>,
        tokio::net::tcp::OwnedWriteHalf,
    ) {
        let client = TcpStream::connect(addr).await.unwrap();
        let (read, mut write) = client.into_split();
        let mut lines = BufReader::new(read);
        let banner = gather_until(&mut lines, PROMPT_CALL).await;
        assert!(banner.contains(PROMPT_CALL), "{banner}");
        write
            .write_all(format!("{call}\r\n").as_bytes())
            .await
            .unwrap();
        let mut hello = String::new();
        lines.read_line(&mut hello).await.unwrap();
        assert!(hello.contains("de FATHOM"), "{hello}");
        assert!(hello.contains("Fathom >"), "{hello}");
        (lines, write)
    }

    #[tokio::test]
    async fn logger_columns_and_aggregator_comment_parse() {
        let (tx, _) = broadcast::channel(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let incoming = tx.clone();
        let history = Arc::new(Mutex::new(SpotHistory::new()));
        let past = Arc::clone(&history);
        let who = identity();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = session(socket, incoming.subscribe(), past, &who, None).await;
        });
        let (mut lines, mut write) = read_prompt_and_call(addr, "W8IXAA").await;
        let line = spot("W1AMXY", "CQ CQ DE W1AMXY W1AMXY", SkimQuality::Valid);
        history.lock().push(line.clone());
        tx.send(line.clone()).unwrap();
        let mut got = String::new();
        lines.read_line(&mut got).await.unwrap();
        let got = got.trim();
        let parsed = parse_skimmer_spot(got).unwrap_or_else(|| panic!("{got}"));
        assert_eq!(parsed.spotter, "N0CALL-#");
        assert!((parsed.frequency_khz - 7000.4).abs() < 0.05);
        assert_eq!(parsed.call, "W1AMXY");
        assert_eq!(parsed.snr_db, 24);
        assert_eq!(parsed.wpm, 18);
        assert_eq!(parsed.activity, "CQ");
        assert_eq!(parsed.quality, SkimQuality::Valid);
        assert_eq!(parsed.time_utc, "1730");
        assert_eq!(&got.as_bytes()[..5], b"DX de");

        write.write_all(b"SH/DX 5\r\n").await.unwrap();
        let mut shown = String::new();
        lines.read_line(&mut shown).await.unwrap();
        assert!(parse_skimmer_spot(shown.trim()).is_some(), "{shown}");
        let mut prompt = String::new();
        lines.read_line(&mut prompt).await.unwrap();
        assert!(prompt.contains("Fathom >"), "{prompt}");

        write
            .write_all(b"SET/SKIMMERQUALITY BUSTED\r\n")
            .await
            .unwrap();
        let mut ack = String::new();
        lines.read_line(&mut ack).await.unwrap();
        assert!(ack.contains("BUSTED"), "{ack}");
        let mut prompt = String::new();
        lines.read_line(&mut prompt).await.unwrap();
        tx.send(spot("W1AMXY", "CQ DE W1AMXY", SkimQuality::Valid))
            .unwrap();
        let hidden = timeout(
            Duration::from_millis(150),
            lines.read_line(&mut String::new()),
        )
        .await;
        assert!(
            hidden.is_err(),
            "a VALID spot must stay off a BUSTED filter"
        );
        tx.send(spot("W1AMXZ", "CQ DE W1AMXZ", SkimQuality::Busted))
            .unwrap();
        let mut bust = String::new();
        lines.read_line(&mut bust).await.unwrap();
        assert_eq!(
            parse_skimmer_spot(bust.trim()).unwrap().quality,
            SkimQuality::Busted
        );

        write.write_all(b"SKIMMER/SETT\r\n").await.unwrap();
        let mut body = String::new();
        loop {
            let mut row = String::new();
            lines.read_line(&mut row).await.unwrap();
            if row.contains("Fathom >") {
                break;
            }
            body.push_str(&row);
        }
        assert!(body.contains("Callsign=N0CALL"), "{body}");
        assert!(body.contains("Grid=FN31"), "{body}");
        assert!(body.contains("Band=40"), "{body}");
        assert!(body.contains("SpotsSent=3\r\n"), "{body}");
        assert!(!body.to_ascii_lowercase().contains("reversebeacon.net"));

        write.write_all(b"BYE\r\n").await.unwrap();
        let mut bye = String::new();
        lines.read_line(&mut bye).await.unwrap();
        assert!(bye.contains("73"), "{bye}");
    }

    #[tokio::test]
    async fn a_logger_colors_calls_and_can_stop_and_start_the_spots() {
        let (tx, _) = broadcast::channel(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let history = Arc::new(Mutex::new(SpotHistory::new()));
        let who = identity();
        let logger = Arc::clone(&who.logger);
        let tx_loop = tx.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let rx = tx_loop.subscribe();
                let history = Arc::clone(&history);
                let who = who.clone();
                tokio::spawn(async move {
                    let _ = session(socket, rx, history, &who, None).await;
                });
            }
        });
        let (mut lines, mut write) = read_prompt_and_call(addr, "W1AMXY").await;
        for line in [
            "SKIMMER/STATUS S52AMXB 14017.0 DUPE",
            "skimmer/status vp8axdx/p 14025.0 newcty",
            "SKIMMER/STATUS K1ABC 7025.0 NOTCFM",
            "SKIMMER/STATUS K1ABC 7025.0 NONE",
        ] {
            write
                .write_all(format!("{line}\r\n").as_bytes())
                .await
                .unwrap();
            let mut prompt = String::new();
            lines.read_line(&mut prompt).await.unwrap();
            assert!(prompt.contains("Fathom >"), "{line}: {prompt}");
        }
        let marks = logger.marks();
        let codes: Vec<(&str, &str)> = marks
            .iter()
            .map(|mark| (mark.call.as_str(), mark.code.as_str()))
            .collect();
        assert_eq!(codes, vec![("S52AMXB", "DUPE"), ("VP8AXDX", "NEWCTY")]);
        assert!((marks[0].khz - 14017.0).abs() < 1e-9);

        write.write_all(b"SKIMMER/STOP\r\n").await.unwrap();
        lines.read_line(&mut String::new()).await.unwrap();
        assert!(logger.stopped());
        tx.send(spot("K8AXLR", "CQ DE K8AXLR K8AXLR", SkimQuality::Valid))
            .unwrap();
        let held = timeout(
            Duration::from_millis(150),
            lines.read_line(&mut String::new()),
        )
        .await;
        assert!(held.is_err(), "no spots while stopped");
        write.write_all(b"SKIMMER/START\r\n").await.unwrap();
        lines.read_line(&mut String::new()).await.unwrap();
        tx.send(spot("W1AMXY", "CQ DE W1AMXY", SkimQuality::Valid))
            .unwrap();
        let mut got = String::new();
        lines.read_line(&mut got).await.unwrap();
        assert_eq!(parse_skimmer_spot(got.trim()).unwrap().call, "W1AMXY");

        write
            .write_all(b"SKIMMER/LO_FREQ 7020000\r\n")
            .await
            .unwrap();
        let mut note = String::new();
        lines.read_line(&mut note).await.unwrap();
        assert!(note.contains("LO_FREQ ignored"), "{note}");
    }

    #[tokio::test]
    async fn two_clients_both_receive_the_same_spot() {
        let (tx, _) = broadcast::channel(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let history = Arc::new(Mutex::new(SpotHistory::new()));
        let tx_loop = tx.clone();
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let rx = tx_loop.subscribe();
                let history = Arc::clone(&history);
                let who = identity();
                tokio::spawn(async move {
                    let _ = session(socket, rx, history, &who, None).await;
                });
            }
        });
        let (mut a_lines, _a_write) = read_prompt_and_call(addr, "W1AMXY").await;
        let (mut b_lines, _b_write) = read_prompt_and_call(addr, "N7AXZR").await;
        tx.send(spot("K8AXLR", "CQ DE K8AXLR K8AXLR", SkimQuality::Valid))
            .unwrap();
        let mut a = String::new();
        let mut b = String::new();
        a_lines.read_line(&mut a).await.unwrap();
        b_lines.read_line(&mut b).await.unwrap();
        assert_eq!(parse_skimmer_spot(a.trim()).unwrap().call, "K8AXLR");
        assert_eq!(parse_skimmer_spot(b.trim()).unwrap().call, "K8AXLR");
    }

    #[tokio::test]
    async fn a_wrong_password_is_refused() {
        let (tx, _) = broadcast::channel(4);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut who = identity();
        who.password = Some("secret".into());
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = session(
                socket,
                tx.subscribe(),
                Arc::new(Mutex::new(SpotHistory::new())),
                &who,
                None,
            )
            .await;
        });
        let client = TcpStream::connect(addr).await.unwrap();
        let (read, mut write) = client.into_split();
        let mut lines = BufReader::new(read);
        let banner = gather_until(&mut lines, PROMPT_CALL).await;
        assert!(banner.contains(PROMPT_CALL));
        write.write_all(b"W8IXAA\r\n").await.unwrap();
        let password = gather_until(&mut lines, PROMPT_PASSWORD).await;
        assert!(password.contains(PROMPT_PASSWORD), "{password}");
        write.write_all(b"nope\r\n").await.unwrap();
        let mut denied = String::new();
        lines.read_line(&mut denied).await.unwrap();
        assert!(denied.contains("Password not recognized"), "{denied}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn qsy_is_answered_with_what_the_radio_did() {
        assert_eq!(
            qsy_outcome(None, 7025.0).await,
            "QSY ignored: no radio connected"
        );
        let (tx, rx) = std::sync::mpsc::channel::<QsyRequest>();
        let tuner = std::thread::spawn(move || {
            let (hz, reply) = rx.recv().unwrap();
            assert!((hz - 28_019_682.0).abs() < 1e-3);
            reply.send(Ok(None)).unwrap();
            let (_, reply) = rx.recv().unwrap();
            reply.send(Ok(Some("radio in LSB".into()))).unwrap();
            let (_, reply) = rx.recv().unwrap();
            reply.send(Err("no radio connected".into())).unwrap();
        });
        assert_eq!(qsy_outcome(Some(&tx), 28_019.682).await, "QSY 28019.682");
        assert_eq!(
            qsy_outcome(Some(&tx), 7030.0).await,
            "QSY 7030.000 (radio in LSB)"
        );
        assert_eq!(
            qsy_outcome(Some(&tx), 7026.0).await,
            "QSY ignored: no radio connected"
        );
        tuner.join().unwrap();
        // The tuner is gone: nobody can move the radio.
        assert_eq!(
            qsy_outcome(Some(&tx), 7027.0).await,
            "QSY ignored: no radio connected"
        );
    }

    #[tokio::test]
    async fn keepalive_is_enabled_on_the_accepted_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            arm_keepalive(&socket).unwrap();
            assert!(SockRef::from(&socket).keepalive().unwrap());
            socket
        });
        let _client = TcpStream::connect(addr).await.unwrap();
        let _held = server.await.unwrap();
    }

    #[tokio::test]
    async fn a_huge_line_is_dropped() {
        let mut data = vec![b'Q'; 100_000];
        data.push(b'\n');
        let mut read = &data[..];
        let line = next_line(&mut read).await.unwrap().unwrap();
        assert!(line.is_empty(), "{len}", len = line.len());
        assert!(read.is_empty());
    }

    #[test]
    fn quality_words_and_show_commands_parse() {
        assert!(matches!(command("bye"), Command::Bye));
        assert!(matches!(command("SH/DX"), Command::Show(10)));
        assert!(matches!(command("sh/dx 3"), Command::Show(3)));
        match command("SET/SKIMMERQUALITY VALID,QSY") {
            Command::Quality(tags) => {
                assert_eq!(tags, vec![SkimQuality::Valid, SkimQuality::Qsy]);
            }
            other => panic!("{other:?}"),
        }
        match command("SET/FILTER CQ") {
            Command::CqOnly(true) => {}
            other => panic!("{other:?}"),
        }
        assert!(matches!(command("SKIMMER/SETT"), Command::Sett));
        assert!(matches!(command("SET/NOFILTER"), Command::NoFilter));
        assert!(matches!(command("SET/FILTER BAND 40"), Command::Band(band) if band == "40"));
        assert!(matches!(
            command("SET/FILTER WPM 15 30"),
            Command::Wpm(15, 30)
        ));
    }

    #[test]
    fn a_client_can_keep_one_band_one_call_and_a_speed_range() {
        let mut filter = ClientFilter {
            band: Some("40".into()),
            call_pattern: Some("W1*".into()),
            wpm_min: Some(15),
            wpm_max: Some(25),
            ..ClientFilter::default()
        };
        let line = spot("W1AMXY", "CQ DE W1AMXY", SkimQuality::Valid);
        assert!(filter.allows(&line), "{line}");
        filter.call_pattern = Some("K*".into());
        assert!(!filter.allows(&line));
        filter.call_pattern = Some("W1*".into());
        filter.band = Some("20".into());
        assert!(!filter.allows(&line));
    }

    #[test]
    fn sixty_meters_follows_the_live_dial() {
        assert_eq!(band_of(5_357.0), "60");
        assert_eq!(band_of(5_403.5), "60");
        assert_eq!(band_of(7_000.0), "40");
        let who = identity();
        *who.dial_khz.lock() = 5_357.0;
        let body = sett_reply(&who);
        assert!(body.contains("Dial=5357.0"), "{body}");
        assert!(body.contains("Band=60"), "{body}");
        *who.dial_khz.lock() = 14_025.0;
        let body = sett_reply(&who);
        assert!(body.contains("Band=20"), "{body}");
        assert!(body.contains("Dial=14025.0"), "{body}");
    }

    #[test]
    fn history_drops_old_spots_and_stops_at_five_hundred() {
        let mut history = SpotHistory::new();
        let now = SystemTime::now();
        history.push_at("old".into(), now - Duration::from_secs(31 * 60));
        assert!(
            history.is_empty(),
            "a spot older than 30 minutes is dropped"
        );
        for i in 0..600 {
            history.push_at(format!("line {i}"), now);
        }
        assert_eq!(history.len(), HISTORY_MAX_COUNT);
        let lines = history.lines();
        assert_eq!(lines.first().map(String::as_str), Some("line 100"));
        assert_eq!(lines.last().map(String::as_str), Some("line 599"));
        assert_eq!(history.replay().len(), LOGIN_REPLAY);
        assert_eq!(
            history.replay().last().map(String::as_str),
            Some("line 599")
        );
    }

    #[tokio::test]
    async fn a_spot_sent_during_login_arrives_once() {
        let (tx, _) = broadcast::channel(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let history = Arc::new(Mutex::new(SpotHistory::new()));
        // Subscribed at connect, the way `serve` does, before the spot goes out.
        let rx = tx.subscribe();
        let line = spot("K6AXSS", "CQ DE K6AXSS K6AXSS", SkimQuality::Valid);
        history.lock().push(line.clone());
        tx.send(line.clone()).unwrap();
        let past = Arc::clone(&history);
        let who = identity();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = session(socket, rx, past, &who, None).await;
        });
        let (mut lines, _write) = read_prompt_and_call(addr, "W8IXAA").await;
        let mut seen = 0;
        loop {
            let mut got = String::new();
            match timeout(Duration::from_millis(300), lines.read_line(&mut got)).await {
                Ok(Ok(n)) if n > 0 => {
                    if got.trim_end() == line {
                        seen += 1;
                    }
                }
                _ => break,
            }
        }
        assert_eq!(seen, 1, "the first spot came {seen} times");
        // A later, new spot still comes through live.
        let _ = tx.send(spot("W1AMXY", "CQ DE W1AMXY W1AMXY", SkimQuality::Valid));
    }

    #[tokio::test]
    async fn login_replays_a_short_tail_and_show_can_ask_for_more() {
        let (tx, _) = broadcast::channel(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let history = Arc::new(Mutex::new(SpotHistory::new()));
        for n in 0..25 {
            history.lock().push(spot(
                "W1AMXY",
                &format!("CQ DE W1AMXY {n}"),
                SkimQuality::Valid,
            ));
        }
        let past = Arc::clone(&history);
        let who = identity();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = session(socket, tx.subscribe(), past, &who, None).await;
        });
        let (mut lines, mut write) = read_prompt_and_call(addr, "W8IXAA").await;
        let mut replayed = 0;
        loop {
            let mut line = String::new();
            match timeout(Duration::from_millis(200), lines.read_line(&mut line)).await {
                Ok(Ok(n)) if n > 0 && line.starts_with("DX de") => replayed += 1,
                _ => break,
            }
        }
        assert_eq!(replayed, LOGIN_REPLAY, "login must not dump the whole log");
        write.write_all(b"SH/DX 20\r\n").await.unwrap();
        let mut shown = 0;
        loop {
            let mut line = String::new();
            lines.read_line(&mut line).await.unwrap();
            if line.contains("Fathom >") {
                break;
            }
            if line.starts_with("DX de") {
                shown += 1;
            }
        }
        assert_eq!(shown, 20);
    }

    fn heard(call: &str, khz: f64, confirmed: bool) -> Spot {
        Spot {
            callsign: call.into(),
            frequency_khz: khz,
            rf_hz: khz * 1000.0,
            frequency_hz: 600.0,
            wpm: 22.0,
            snr_db: 18.0,
            time_utc: "1200".into(),
            text: format!("CQ {call}"),
            confirmed,
            copies: 2,
            copies_needed: 2,
            in_master: false,
            stale: false,
            quality: SkimQuality::default(),
        }
    }

    #[test]
    fn gate_spots_a_station_once_per_window() {
        let mut gate = SpotGate::new();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(
            !gate.admit(&heard("K1ABC", 7025.0, false), t0),
            "unconfirmed stays local"
        );
        assert!(gate.admit(&heard("K1ABC", 7025.0, true), t0));
        assert!(!gate.admit(&heard("k1abc", 7025.4, true), t0 + Duration::from_secs(5)));
        assert!(gate.admit(&heard("W2AXYZ", 7025.0, true), t0 + Duration::from_secs(5)));
        assert!(
            gate.admit(&heard("K1ABC", 7030.0, true), t0 + Duration::from_secs(6)),
            "moved, new spot"
        );
        assert!(!gate.admit(&heard("K1ABC", 7025.0, true), t0 + Duration::from_secs(599)));
        assert!(gate.admit(&heard("K1ABC", 7025.0, true), t0 + Duration::from_secs(601)));
    }

    #[test]
    fn gate_never_spots_a_station_no_longer_heard() {
        let mut gate = SpotGate::new();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(gate.admit(&heard("K1AMXT", 28051.0, true), t0));
        // Ten minutes on, the call is still confirmed from copies that are
        // minutes old, but nothing new was heard.
        let old = Spot {
            stale: true,
            ..heard("K1AMXT", 28051.0, true)
        };
        assert!(!gate.admit(&old, t0 + Duration::from_secs(601)));
        assert!(gate.admit(
            &heard("K1AMXT", 28051.0, true),
            t0 + Duration::from_secs(602)
        ));
    }

    #[test]
    fn gate_never_spots_from_a_garbled_dial() {
        let mut gate = SpotGate::new();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        // What a TS-2000 with auto-info on produced: dial read as 3 Hz.
        for khz in [-0.2, 0.3, 0.7, 1.6, 2.1, 7.026e25, f64::NAN] {
            assert!(!gate.admit(&heard("W1AMXY", khz, true), t0), "{khz}");
        }
        assert!(gate.admit(&heard("W1AMXY", 136.5, true), t0));
        assert!(gate.admit(&heard("W1AMXY", 10_368_100.0, true), t0));
    }

    #[test]
    fn logins_with_a_cluster_ssid_are_accepted() {
        for call in [
            "W1AMXY",
            "W1AMXY-1",
            "W1AMXY-2",
            "W1AMXY-15",
            "W4/W1AMXY",
            "W1AMXY/P",
            "W1AMXY/P-1",
        ] {
            assert!(login_call_ok(call), "{call}");
        }
        for call in ["W1AMXY-", "W1AMXY-123", "W1AMXY-X", "-1", "HELLO"] {
            assert!(!login_call_ok(call), "{call}");
        }
    }

    #[test]
    fn logger_housekeeping_commands_are_acknowledged() {
        for line in [
            "SET/NAME Hiram",
            "set/qth Newington CT",
            "SET/QRA FN31",
            "SET/LOCATION 33 N 82 W",
            "SET/PAGE 0",
        ] {
            assert!(matches!(command(line), Command::Accepted(_)), "{line}");
        }
        assert!(matches!(command("UNSET/FILTER"), Command::NoFilter));
        assert!(matches!(command("unset/filter dx/1"), Command::NoFilter));
        assert!(matches!(command("SET/NOFILTER"), Command::NoFilter));
        assert!(matches!(command("HELP"), Command::Help));
        assert!(matches!(command("help sh/dx"), Command::Help));
        assert!(matches!(command("FOO/BAR"), Command::Unknown));
        // The filters that do something are still parsed as before.
        assert!(matches!(command("SET/FILTER CQ"), Command::CqOnly(true)));
    }
}
