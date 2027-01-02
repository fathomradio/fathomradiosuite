// SPDX-License-Identifier: GPL-2.0-or-later

//! Who owns the radio, and the in-process bus used when no daemon is running.
//!
//! [`RigHub::claim`] grants ownership. A second peer is [`IpcError::RadioBusy`].
//! [`RigHub::update`] rejects a snapshot from anyone else. [`RigHub::queue_qsy`]
//! records a tune request without changing the owner. [`Bus`] delivers cloned
//! events to in-process subscribers.

use std::sync::mpsc::{self, Receiver, Sender};

use serde::{Deserialize, Serialize};

use crate::{IpcError, SuiteEvent, SuitePeer};

/// Dial, mode, and split published by the radio owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigSnapshot {
    /// Peer that owns the radio.
    pub owner: SuitePeer,
    /// Dial frequency in hertz.
    pub freq_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Short radio name, such as `rigctld` or `none`.
    pub radio: String,
    /// Split is on.
    pub split: bool,
    /// Transmit frequency in hertz. Zero when split is off.
    pub tx_freq_hz: u64,
    /// Passband in hertz.
    pub passband_hz: i32,
    /// The pitch of the radio's CW sidetone in hertz, which is where a signal
    /// on the dial is heard. None when the radio does not say. API 1.49.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cw_pitch_hz: Option<u16>,
}

impl Default for RigSnapshot {
    fn default() -> Self {
        Self {
            owner: SuitePeer::Station,
            freq_hz: 0,
            mode: String::new(),
            radio: "none".into(),
            split: false,
            tx_freq_hz: 0,
            passband_hz: 0,
            cw_pitch_hz: None,
        }
    }
}

/// A tune request. It does not by itself change the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QsyRequest {
    /// Dial frequency in hertz.
    pub freq_hz: u64,
    /// Mode, when the request includes one.
    pub mode: Option<String>,
    /// Callsign the operator is moving to.
    pub call: String,
}

/// One spot on the bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotNotice {
    /// Spotted callsign.
    pub call: String,
    /// Frequency in hertz.
    pub freq_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Signal report. Zero when the spot has none.
    pub snr: i32,
    /// Grid. Empty when unknown.
    pub grid: String,
    /// Free text.
    pub comment: String,
    /// Who published it.
    pub peer: SuitePeer,
    /// Stable ID from the publisher, the same on every retry or replay
    /// (station API 1.2). Empty from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub event_id: String,
    /// UTC of the observation or contact, milliseconds since 1970 (station
    /// API 1.2). `None` from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ms: Option<i64>,
}

/// One item for FathomMap: a packet position, a satellite pass, a receiver
/// observation (station API 1.3). The station relays it unchanged to 1.3
/// clients. A position comes only from what the source reported or a
/// Maidenhead locator; never from a callsign.
///
/// Station API 1.5 adds `path` and `footprint_km`. Readers before 1.5 ignore
/// them and still see the point.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MapNotice {
    /// Stable ID from the publisher, the same on every retry or replay.
    pub event_id: String,
    /// Map layer, such as `aprs`, `satellite` or `sdr`.
    pub layer: String,
    /// Text to show, usually a callsign or object name.
    pub label: String,
    /// UTC of the observation, milliseconds since 1970. `None` when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ms: Option<i64>,
    /// Reported latitude, degrees north.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<f64>,
    /// Reported longitude, degrees east.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<f64>,
    /// Uncertainty of the position, kilometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision_km: Option<f64>,
    /// Maidenhead locator. Empty when none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locator: String,
    /// Frequency in hertz, shown only. Selecting an item never tunes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freq_hz: Option<u64>,
    /// A prediction, such as a satellite pass, rather than something heard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub predicted: bool,
    /// A line to draw, such as a satellite ground track: `[lat, lon]` pairs
    /// in order, at most [`MapNotice::MAX_PATH`]. Readers split it where it
    /// crosses the edge of the map. Empty when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<[f64; 2]>,
    /// Radius of a coverage circle around `lat` and `lon`, kilometres along
    /// the ground, such as a satellite footprint. Needs a position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint_km: Option<f64>,
    /// The publishing app, such as `fathomsatellite`, shown as the source.
    /// A string rather than a [`SuitePeer`] so apps without a peer name can
    /// publish and older readers never meet an unknown peer.
    pub source: String,
}

impl MapNotice {
    /// Most points a `path` may hold.
    pub const MAX_PATH: usize = 1024;

    /// Half the earth's circumference, kilometres: the largest footprint.
    pub const MAX_FOOTPRINT_KM: f64 = 20_015.0;

    /// Why the notice should not be sent, if anything: an empty ID, layer or
    /// label, half a coordinate, a coordinate out of range, a path that is too
    /// long or leaves the globe, or a footprint without a position.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.event_id.trim().is_empty() {
            return Some("map observation needs an event_id");
        }
        if self.layer.trim().is_empty()
            || self.label.trim().is_empty()
            || self.source.trim().is_empty()
        {
            return Some("map observation needs a layer, a label and a source");
        }
        match (self.lat, self.lon) {
            (None, None) => {}
            (Some(lat), Some(lon)) if on_globe(lat, lon) => {}
            (Some(_), Some(_)) => return Some("map observation coordinate is out of range"),
            _ => return Some("map observation needs both latitude and longitude"),
        }
        self.shape_problem()
    }

    fn shape_problem(&self) -> Option<&'static str> {
        if self.path.len() > Self::MAX_PATH {
            return Some("map observation path has too many points");
        }
        if !self.path.iter().all(|&[lat, lon]| on_globe(lat, lon)) {
            return Some("map observation path point is out of range");
        }
        match self.footprint_km {
            None => None,
            Some(_) if self.lat.is_none() => Some("map observation footprint needs a position"),
            Some(km) if km.is_finite() && km > 0.0 && km <= Self::MAX_FOOTPRINT_KM => None,
            Some(_) => Some("map observation footprint is out of range"),
        }
    }
}

fn on_globe(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
}

/// A request to point an antenna, from an explicit operator action such as
/// a "Point here" button (station API 1.6). Selecting an item on the map
/// never sends one. The station relays it and moves nothing; whoever runs
/// the rotator for the station owner decides whether and when to act.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointRequest {
    /// Stable ID from the requester, the same on a retry.
    pub request_id: String,
    /// What to point at, such as a call, grid or satellite name.
    pub target: String,
    /// Bearing from the station, degrees clockwise from true north, 0 to <360.
    pub azimuth_deg: f64,
    /// Elevation above the horizon, degrees, for an az/el rotator. `None`
    /// for azimuth only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation_deg: Option<f64>,
    /// The target's position, when known. Both or neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<f64>,
    /// The azimuth is the long path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub long_path: bool,
    /// The asking client's id. The station sets it from the connection and
    /// ignores what the sender wrote.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl PointRequest {
    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.request_id.trim().is_empty() || self.target.trim().is_empty() {
            return Some("point request needs a request_id and a target");
        }
        if !(self.azimuth_deg.is_finite() && (0.0..360.0).contains(&self.azimuth_deg)) {
            return Some("point request azimuth must be at least 0 and under 360");
        }
        if self
            .elevation_deg
            .is_some_and(|e| !(e.is_finite() && (-90.0..=90.0).contains(&e)))
        {
            return Some("point request elevation must be between -90 and 90");
        }
        match (self.lat, self.lon) {
            (None, None) => None,
            (Some(lat), Some(lon)) if on_globe(lat, lon) => None,
            (Some(_), Some(_)) => Some("point request coordinate is out of range"),
            _ => Some("point request needs both latitude and longitude"),
        }
    }
}

/// A request to open a contact in the logger for review, from an explicit
/// operator action such as a "Send to Logger" button (station API 1.9).
/// Hearing or selecting a station never sends one. The logger shows a draft
/// and saves nothing until the operator does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRequest {
    /// Stable ID from the requester, the same on a retry.
    pub request_id: String,
    /// The station to log.
    pub call: String,
    /// Where it was heard, on the air, in hertz.
    pub freq_hz: u64,
    /// ADIF mode, such as `CW` or `FT8`.
    pub mode: String,
    /// UTC milliseconds since 1970 when it was heard. `None` when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ms: Option<i64>,
    /// Locator the station sent, if it sent one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grid: String,
    /// Text for the operator, such as the copy it came from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The contest exchange the operator sent, without a report (API 1.36).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exchange_sent: String,
    /// The contest exchange the station sent, without a report (API 1.36).
    /// Never made up from anything but what was received.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exchange_rcvd: String,
    /// The asking client's id. The station sets it from the connection and
    /// ignores what the sender wrote.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl DraftRequest {
    /// Longest exchange, in characters.
    pub const MAX_EXCHANGE: usize = 40;
    /// Longest `note`, in characters.
    pub const MAX_NOTE: usize = 200;

    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if [&self.request_id, &self.call, &self.mode]
            .iter()
            .any(|field| field.trim().is_empty())
        {
            return Some("draft request needs a request_id, a call and a mode");
        }
        if self.call.len() > 20
            || !self
                .call
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'/')
        {
            return Some("draft request call must be at most 20 letters, digits and slashes");
        }
        if self.freq_hz == 0 {
            return Some("draft request needs a frequency");
        }
        if self.note.chars().count() > Self::MAX_NOTE {
            return Some("draft request note is longer than 200 characters");
        }
        let exchanges = [&self.exchange_sent, &self.exchange_rcvd];
        if exchanges
            .iter()
            .any(|x| x.chars().count() > Self::MAX_EXCHANGE)
        {
            return Some("draft request exchange is longer than 40 characters");
        }
        if [&self.request_id, &self.mode, &self.grid, &self.note]
            .into_iter()
            .chain(exchanges)
            .any(|field| field.chars().any(char::is_control))
        {
            return Some("draft request has a control character");
        }
        None
    }
}

/// The contest the operator works in, told by the logger on every change and
/// at least every 5 seconds (station API 1.36). It keys, tunes and logs
/// nothing, and is no leave to send.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContestState {
    /// ADIF contest id, such as `ARRL-FIELD-DAY`. Empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub contest: String,
    /// The exchange to send with the next contact, without a report.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exchange: String,
    /// The operator enters without assistance: no app may show spots, or
    /// calls it copied from CW.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unassisted: bool,
    /// The logger's client id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl ContestState {
    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let odd = |t: &String| t.chars().count() > 40 || t.chars().any(char::is_control);
        [&self.contest, &self.exchange]
            .into_iter()
            .any(odd)
            .then_some("contest state has a field that is too long or has a control character")
    }
}

/// What a [`MessageRequest`] asks the owner to play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// Send `text` in Morse.
    #[default]
    Cw,
    /// Play the recorded message named by `text`.
    Voice,
    /// Send `text` in the digital mode that the sending app is set to
    /// (station API 1.39). Older clients do not know this name, so the
    /// station does not send it to them.
    Digital,
}

/// A request to send a CW message or play a recorded voice message, from an
/// explicit operator action such as a contest function key (station API
/// 1.7). The station relays it and keys nothing. The app that sends for the
/// station owner decides whether to act, and then takes the PTT lease like
/// any other transmission.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRequest {
    /// Stable ID from the requester, the same on a retry.
    pub request_id: String,
    pub kind: MessageKind,
    /// For CW, the text with any substitution already done. For voice, the
    /// recorded message's name, such as `cq` or `f2`, or several joined by
    /// `+` when the sender says that it takes parts. For a digital mode,
    /// the text as it is.
    pub text: String,
    /// CW speed in words per minute, 5 to 60. `None` keeps the sender's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wpm: Option<u16>,
    /// For a digital message, the mode it is meant for, by its ADIF name such
    /// as `RTTY` or `PSK31` (API 1.48). An app that is set to another mode
    /// refuses it. Empty for whichever mode is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// The key or button that asked, such as `F2`, for the owner's display.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The asking client's id. The station sets it from the connection and
    /// ignores what the sender wrote.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl MessageRequest {
    /// Longest `text`, in characters.
    pub const MAX_TEXT: usize = 200;

    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.request_id.trim().is_empty() || self.text.trim().is_empty() {
            return Some("message request needs a request_id and text");
        }
        if self.text.chars().count() > Self::MAX_TEXT {
            return Some("message request text is longer than 200 characters");
        }
        if self.text.chars().any(char::is_control) {
            return Some("message request text has a control character");
        }
        if self.kind == MessageKind::Cw && !self.text.chars().all(sendable_in_cw) {
            return Some("message request text has a character CW cannot send");
        }
        if self.wpm.is_some_and(|w| !(5..=60).contains(&w)) {
            return Some("message request speed must be 5 to 60 wpm");
        }
        if self.mode.chars().count() > 20 || self.mode.chars().any(char::is_control) {
            return Some("message request mode is too long or has a control character");
        }
        None
    }
}

/// Letters, digits, space, the punctuation Morse has, and `<` `>` around a
/// prosign such as `<AR>`.
fn sendable_in_cw(c: char) -> bool {
    c.is_ascii_alphanumeric() || " .,?/=+-'():;@\"!&_$<>".contains(c)
}

/// Stop a [`MessageRequest`] (station API 1.7). The owner stops sending at
/// once and drops anything queued behind it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageStop {
    /// The request to stop. Empty stops every request from this client.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub request_id: String,
    /// The asking client's id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

/// Give a CW [`MessageRequest`] another text while it waits or is on the air
/// (station API 1.44). The app that sends takes it when what went out already
/// is the start of `text`, and answers with a [`MessageState`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageChange {
    /// The request to change.
    pub request_id: String,
    /// The whole message as it should be, not only what is left of it.
    pub text: String,
    /// The asking client's id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl MessageChange {
    /// Why it should not be done, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.request_id.trim().is_empty() || self.text.trim().is_empty() {
            return Some("message change needs a request_id and text");
        }
        if self.text.chars().count() > MessageRequest::MAX_TEXT {
            return Some("message change text is longer than 200 characters");
        }
        (!self.text.chars().all(sendable_in_cw))
            .then_some("message change text has a character CW cannot send")
    }
}

/// How far a [`MessageRequest`] got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessagePhase {
    /// It goes on the air now.
    #[default]
    Sending,
    /// It went out whole and the transmitter is unkeyed.
    Sent,
    /// It ended early, or was dropped while it waited.
    Stopped,
    /// It was never taken, for instance because sending is not armed.
    Refused,
}

/// What became of a [`MessageRequest`] (station API 1.35), told by the app
/// that sends for the station owner. The station relays it and keys nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageState {
    /// The request.
    pub request_id: String,
    pub phase: MessagePhase,
    /// Why, for one that was stopped or refused, or a change that was not
    /// taken.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The text that goes or went out, with every change that was taken
    /// (station API 1.44). Empty when the sender does not tell.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The sender's client id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl MessageState {
    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let odd = |t: &String| t.chars().count() > 300 || t.chars().any(char::is_control);
        if self.request_id.trim().is_empty() {
            return Some("message state needs a request_id");
        }
        (odd(&self.request_id) || odd(&self.note) || odd(&self.text))
            .then_some("message state has a field that is too long or has a control character")
    }
}

/// A contact notice. `adif` is the lossless record when the sender has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QsoNotice {
    /// Worked callsign.
    pub call: String,
    /// Frequency in hertz.
    pub freq_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Grid. Empty when unknown.
    pub grid: String,
    /// UTC `YYYYMMDD HHMMSS`.
    pub time_on: String,
    /// Report sent.
    pub rst_sent: String,
    /// Report received.
    pub rst_rcvd: String,
    /// ADIF record, or empty.
    pub adif: String,
    /// Stable ID from the publisher, the same on every retry or replay
    /// (station API 1.2). Empty from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub event_id: String,
    /// UTC of the observation or contact, milliseconds since 1970 (station
    /// API 1.2). `None` from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ms: Option<i64>,
}

/// Which way an audio device runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioDirection {
    /// Samples into the suite.
    Capture,
    /// Samples out to the radio or the speaker.
    Playback,
}

/// Parameters of an open audio stream. The samples are not on the bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioMeta {
    /// Device name.
    pub device: String,
    /// Capture or playback.
    pub direction: AudioDirection,
    /// Frames per second.
    pub sample_rate_hz: u32,
    /// Channels in one frame.
    pub channels: u16,
    /// Sample format, such as `f32`.
    pub sample_format: String,
}

/// Which peer currently owns the radio.
#[derive(Debug, Default)]
pub struct RigHub {
    owner: Option<SuitePeer>,
    last: Option<RigSnapshot>,
    pending: Option<QsyRequest>,
}

impl RigHub {
    /// An empty hub. Nobody owns the radio.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The current owner.
    #[must_use]
    pub fn owner(&self) -> Option<SuitePeer> {
        self.owner
    }

    /// The last snapshot the owner published.
    #[must_use]
    pub fn last(&self) -> Option<&RigSnapshot> {
        self.last.as_ref()
    }

    /// The tune request waiting for the owner, if there is one.
    #[must_use]
    pub fn pending_qsy(&self) -> Option<&QsyRequest> {
        self.pending.as_ref()
    }

    /// Grant `peer` the radio.
    ///
    /// The current owner may claim again. Any other peer is refused.
    ///
    /// # Errors
    ///
    /// [`IpcError::RadioBusy`] when another peer already owns it.
    pub fn claim(&mut self, peer: SuitePeer) -> Result<(), IpcError> {
        if let Some(owner) = self.owner {
            if owner != peer {
                return Err(IpcError::RadioBusy {
                    owner: owner.as_str().into(),
                    peer: peer.as_str().into(),
                });
            }
        }
        self.owner = Some(peer);
        Ok(())
    }

    /// Drop the claim when `peer` is the owner. Anyone else is ignored.
    pub fn release(&mut self, peer: SuitePeer) {
        if self.owner == Some(peer) {
            self.owner = None;
        }
    }

    /// Store `snapshot` when its owner is the current owner.
    ///
    /// # Errors
    ///
    /// [`IpcError::NotOwner`] when `snapshot.owner` is not the current owner.
    pub fn update(&mut self, snapshot: RigSnapshot) -> Result<(), IpcError> {
        if self.owner != Some(snapshot.owner) {
            return Err(IpcError::NotOwner);
        }
        self.last = Some(snapshot);
        Ok(())
    }

    /// Remember a tune request. This does not change the snapshot or the owner.
    pub fn queue_qsy(&mut self, request: QsyRequest) {
        self.pending = Some(request);
    }

    /// Take the pending tune request.
    #[must_use]
    pub fn take_qsy(&mut self) -> Option<QsyRequest> {
        self.pending.take()
    }
}

/// In-process stand-in for the socket. Subscribers receive cloned events.
#[derive(Default)]
pub struct Bus {
    subs: Vec<Sender<SuiteEvent>>,
}

impl Bus {
    /// An empty bus.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A receiver that gets later [`publish`](Self::publish) calls.
    pub fn subscribe(&mut self) -> Receiver<SuiteEvent> {
        let (tx, rx) = mpsc::channel();
        self.subs.push(tx);
        rx
    }

    /// Send `event` to every subscriber that is still listening.
    pub fn publish(&mut self, event: &SuiteEvent) {
        self.subs.retain(|tx| tx.send(event.clone()).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_peer_owns_the_radio() {
        let mut hub = RigHub::new();
        hub.claim(SuitePeer::FathomCw).unwrap();
        assert!(matches!(
            hub.claim(SuitePeer::FathomDigital),
            Err(IpcError::RadioBusy { .. })
        ));
        assert_eq!(
            hub.update(RigSnapshot {
                owner: SuitePeer::FathomLogger,
                freq_hz: 14_025_000,
                mode: "CW".into(),
                radio: "rig".into(),
                ..RigSnapshot::default()
            }),
            Err(IpcError::NotOwner)
        );
        hub.update(RigSnapshot {
            owner: SuitePeer::FathomCw,
            freq_hz: 14_025_000,
            mode: "CW".into(),
            radio: "rig".into(),
            split: true,
            tx_freq_hz: 14_026_000,
            ..RigSnapshot::default()
        })
        .unwrap();
        assert!(hub.last().unwrap().split);
        hub.queue_qsy(QsyRequest {
            freq_hz: 7_074_000,
            mode: Some("USB".into()),
            call: "K1AMXT".into(),
        });
        assert_eq!(hub.take_qsy().unwrap().call, "K1AMXT");
        hub.release(SuitePeer::FathomLogger);
        assert_eq!(hub.owner(), Some(SuitePeer::FathomCw));
        hub.release(SuitePeer::FathomCw);
        hub.claim(SuitePeer::FathomModem).unwrap();
    }

    #[test]
    fn a_subscriber_receives_a_logged_contact() {
        let mut bus = Bus::new();
        let rx = bus.subscribe();
        let event = SuiteEvent::QsoLogged {
            qso: QsoNotice {
                call: "K1AMXT".into(),
                freq_hz: 14_074_000,
                mode: "FT8".into(),
                grid: "FN31".into(),
                time_on: "20261217 194400".into(),
                rst_sent: "-06".into(),
                rst_rcvd: "+02".into(),
                adif: "<CALL:6>K1AMXT<EOR>".into(),
                event_id: "0123456789abcdef0123456789abcdef".into(),
                utc_ms: Some(1_766_000_640_000),
            },
        };
        bus.publish(&event);
        assert_eq!(rx.recv().unwrap(), event);
    }
}
