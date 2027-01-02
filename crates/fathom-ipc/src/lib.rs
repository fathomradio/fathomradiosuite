// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Local IPC for the Fathom suite.
//!
//! [`SuiteEvent`] is the JSON vocabulary. [`frame`] puts each event in a
//! length-prefixed frame on a TCP connection. [`RigHub`] is the in-process
//! record of who owns the radio. [`StationLink`] is the client: if nothing
//! answers on loopback, [`open`] returns [`StationLink::Standalone`] and the
//! caller keeps running.
//!
//! [`wsjtx`] encodes the WSJT-X UDP datagram layout (schema 2 and 3). Sockets
//! opened here bind `127.0.0.1` only.
//!
//! The default station port is [`DEFAULT_PORT`] on `127.0.0.1`. The default
//! WSJT-X UDP port is [`wsjtx::DEFAULT_UDP_PORT`], also on `127.0.0.1`.
//! `fathom-stationd` is the process that listens.

mod choice;
pub mod decode;
pub mod diag;
pub mod event;
pub mod frame;
mod health;
pub mod hub;
mod identity;
pub mod link;
mod logbook;
mod lookup;
mod markers;
mod power;
mod selection;
mod signals;
pub mod tracking;
mod tune;
mod voice;
mod wanted;
pub mod wsjtx;

pub use choice::{identity_of, report_of, ChosenRadio, RadioChoice, RadioChoices, StationAt};
pub use decode::{DecodeNotice, DecoderSetup, DecoderState};
pub use diag::{
    AmplifierReport, ApiVersion, CatHealth, ClientReport, ClockReport, ClockSource, DecoderReport,
    EventKind, ForwardReport, InterlockReport, LeaseReport, RadioAbilities, RadioExtras,
    RadioMeters, RadioReport, RadioState, SecondDial, SetupReport, StationEvent, StationReport,
};
pub use event::{derived_event_id, new_event_id, utc_now_ms};
pub use frame::{decode_frame, encode_frame, Decoder, FRAME_HEADER};
pub use health::HealthItem;
pub use hub::{
    AudioDirection, AudioMeta, Bus, ContestState, DraftRequest, MapNotice, MessageChange,
    MessageKind, MessagePhase, MessageRequest, MessageState, MessageStop, PointRequest, QsoNotice,
    QsyRequest, RigHub, RigSnapshot, SpotNotice,
};
pub use identity::StationIdentity;
pub use link::{open, probe, ConnectOptions, Probe, Server, Session, StationLink};
pub use logbook::{LogAdded, LogAnswer, LogAsk, LogEntry, LogLine, LogRequest};
pub use lookup::{look_up, LookupAnswer, LookupRequest};
pub use markers::{BandMarker, BandMarkers};
pub use power::{radio_power, PowerAnswer, PowerRequest};
pub use selection::Selection;
pub use signals::{SignalAt, SignalsHeard};
pub use tracking::{
    ActivityNotice, Band, DialStep, PointStep, PointingReport, RotatorLimits, RotatorState,
    TrackingEnd, TrackingGrant, TrackingReport, TrackingRequest, TrackingStep, UplinkStep,
};
pub use tune::{tune_radio, TuneAnswer, TuneRequest, TxAudio};
pub use voice::{VoiceSound, VoiceState, VoxArm, VoxState};
pub use wanted::DecoderWanted;
pub use wsjtx::WsjtxMessage;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Crate version carried in [`SuiteEvent::Hello`] and [`SuiteEvent::Welcome`].
pub const VERSION: &str = "0.1.0";

/// TCP port `fathom-stationd` listens on, unless the operator chooses another loopback port.
pub const DEFAULT_PORT: u16 = 7311;

/// Largest JSON payload a frame may carry.
pub const MAX_FRAME: usize = 256 * 1024;

/// A program on the suite bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuitePeer {
    /// CW app.
    FathomCw,
    /// Digital QSO app.
    FathomDigital,
    /// HF modem.
    FathomModem,
    /// Logbook.
    FathomLogger,
    /// The station daemon, when it is running.
    Station,
    /// A program speaking the WSJT-X UDP protocol.
    WsjtX,
    /// Satellite tracking app. API 1.4.
    FathomSatellite,
    /// SDR receiver app. API 1.4.
    FathomSdr,
    /// A program that is not part of the suite. The station lets it listen,
    /// report and ask the operator, and nothing else. API 1.23.
    Plugin,
}

impl SuitePeer {
    /// Short name used in messages.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FathomCw => "fathomcw",
            Self::FathomDigital => "fathomdigital",
            Self::FathomModem => "fathommodem",
            Self::FathomLogger => "fathomlogger",
            Self::Station => "fathom-stationd",
            Self::WsjtX => "wsjt-x",
            Self::FathomSatellite => "fathomsatellite",
            Self::FathomSdr => "fathomsdr",
            Self::Plugin => "plugin",
        }
    }

    /// The first API version whose readers know this name. An older reader
    /// fails on the whole frame, so the station never sends it one.
    #[must_use]
    pub fn since(self) -> ApiVersion {
        match self {
            Self::FathomSatellite | Self::FathomSdr => ApiVersion::PEERS,
            Self::Plugin => ApiVersion::PLUGINS,
            _ => ApiVersion::ORIGINAL,
        }
    }

    /// Whether the station takes this event from such a peer. The suite's own
    /// apps are held to their leases and to the operator's settings instead.
    ///
    /// A plugin never keys, tunes, moves an antenna or writes a contact. It
    /// can ask for a bearing or a contact, which the operator then decides.
    #[must_use]
    pub fn may_send(self, event: &SuiteEvent) -> bool {
        self != Self::Plugin
            || matches!(
                event,
                SuiteEvent::Hello { .. }
                    | SuiteEvent::Bye { .. }
                    | SuiteEvent::DiagnosticsRequest { .. }
                    | SuiteEvent::AppHealth { .. }
                    | SuiteEvent::Spot { .. }
                    | SuiteEvent::MapObservation { .. }
                    | SuiteEvent::Decode { .. }
                    | SuiteEvent::DecoderState { .. }
                    | SuiteEvent::Activity { .. }
                    | SuiteEvent::DraftRequest { .. }
                    | SuiteEvent::PointRequest { .. }
            )
    }
}

/// Why a PTT lease ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseReason {
    /// The holder released it.
    Client,
    /// The holder's connection closed.
    Disconnect,
    /// The lease deadline passed.
    Timeout,
    /// The PTT watchdog unkeyed the radio.
    Watchdog,
    /// The station is stopping, or its operator stopped transmitting.
    Shutdown,
}

/// One JSON message on the suite bus.
///
/// New events arrive in later minor versions of [`ApiVersion`], so a match
/// on this enum needs a wildcard arm. A frame whose `type` this crate does
/// not know is skipped by [`Decoder`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SuiteEvent {
    /// A client is up.
    Hello {
        /// Which program.
        peer: SuitePeer,
        /// Its version string.
        version: String,
        /// Id used for the PTT lease. Unique on this connection.
        client: String,
        /// API the client speaks. Absent from a 1.0 client.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        api: Option<ApiVersion>,
    },
    /// The station accepted the connection.
    Welcome {
        /// Station protocol version.
        version: String,
        /// API the station speaks. Absent from a 1.0 station.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        api: Option<ApiVersion>,
    },
    /// The peer is leaving.
    Bye {
        /// Client id from [`SuiteEvent::Hello`].
        client: String,
    },
    /// Dial, mode, and split from the radio owner.
    RigState {
        /// Current radio.
        snapshot: RigSnapshot,
    },
    /// Ask to become the radio owner. The station denies this while it is up.
    Claim {
        /// Who wants the radio.
        peer: SuitePeer,
        /// Client id.
        client: String,
    },
    /// The claim was refused.
    ClaimDenied {
        /// Who owns it now.
        owner: SuitePeer,
        /// Who asked.
        peer: SuitePeer,
    },
    /// The owner is giving the radio up. The station ignores this from a client.
    Release {
        /// Who is releasing.
        peer: SuitePeer,
        /// Client id.
        client: String,
    },
    /// Ask the owner to tune, and name the station being worked.
    Qsy {
        /// Dial frequency in hertz.
        freq_hz: u64,
        /// Mode, when the request includes one.
        mode: Option<String>,
        /// Callsign the operator is moving to. May be empty.
        call: String,
    },
    /// Set the dial and, optionally, the mode.
    SetDial {
        /// Dial frequency in hertz.
        freq_hz: u64,
        /// Mode token such as `USB` or `CW`.
        mode: Option<String>,
        /// Passband in hertz. Zero leaves the radio's current passband.
        passband_hz: Option<i32>,
    },
    /// Turn split on or off, and optionally set the transmit frequency.
    SetSplit {
        /// Split enabled.
        enabled: bool,
        /// Transmit frequency in hertz when split is on.
        tx_freq_hz: Option<u64>,
    },
    /// A frequency observation that does not change who owns the radio.
    ///
    /// WSJT-X UDP status datagrams become this event. They do not tune and
    /// they do not key.
    Dial {
        /// Dial frequency in hertz.
        freq_hz: u64,
        /// Mode token.
        mode: String,
        /// Passband in hertz.
        passband_hz: i32,
        /// Split enabled.
        split: bool,
        /// Transmit frequency in hertz.
        tx_freq_hz: u64,
        /// Where the observation came from.
        source: SuitePeer,
    },
    /// Ask for the transmit lease.
    PttRequest {
        /// Client id from hello.
        client: String,
        /// How long the lease may be held, in milliseconds. Zero means the station maximum.
        hold_ms: u64,
    },
    /// The lease was granted. Only this client may key.
    PttGrant {
        /// Client id.
        client: String,
        /// Lease number.
        lease: u64,
        /// Granted hold, in milliseconds, after the station cap.
        hold_ms: u64,
    },
    /// The lease was refused.
    PttDeny {
        /// Client id that asked.
        client: String,
        /// Who holds it, or `passive receive` when the station will not key.
        holder: String,
    },
    /// Key, if this client holds `lease`.
    PttKey {
        /// Client id.
        client: String,
        /// Lease number from the grant.
        lease: u64,
    },
    /// Unkey without giving up the lease.
    PttUnkey {
        /// Client id.
        client: String,
        /// Lease number.
        lease: u64,
    },
    /// Give the lease up and unkey.
    PttRelease {
        /// Client id.
        client: String,
        /// Lease number.
        lease: u64,
    },
    /// The lease is gone and the transmitter is unkeyed.
    PttReleased {
        /// Client id that held it.
        client: String,
        /// Lease number.
        lease: u64,
        /// Why it ended.
        reason: ReleaseReason,
    },
    /// Whether the transmitter is keyed under the current lease.
    PttState {
        /// Client id.
        client: String,
        /// Lease number.
        lease: u64,
        /// Keyed when true.
        keyed: bool,
    },
    /// A spot any app may show.
    Spot {
        /// The spot.
        spot: SpotNotice,
    },
    /// A contact to hand to the logbook.
    QsoLogged {
        /// The contact.
        qso: QsoNotice,
    },
    /// Capture or playback parameters. Samples stay on the machine that opened the device.
    Audio {
        /// The stream.
        audio: AudioMeta,
    },
    /// Drop the current decode list.
    ClearDecodes {
        /// Window number from a WSJT-X UDP Clear datagram. Zero is the main window.
        window: u8,
    },
    /// The station could not do what was asked.
    Fault {
        /// Text safe to show the operator.
        text: String,
    },
    /// Whether the radio is answering CAT. Sent on a change, and after the
    /// welcome. API 1.1.
    CatHealth {
        /// The CAT link.
        health: CatHealth,
    },
    /// Ask the station for a [`StationReport`]. API 1.1.
    DiagnosticsRequest {
        /// Client id from hello.
        client: String,
    },
    /// The station's answer to [`SuiteEvent::DiagnosticsRequest`], sent to
    /// the asking client only. API 1.1.
    Diagnostics {
        /// What the station knows about itself.
        report: Box<StationReport>,
    },
    /// An item for FathomMap. Relayed only to 1.3 clients. API 1.3.
    MapObservation {
        /// The item.
        observation: MapNotice,
    },
    /// Ask the station owner to point an antenna. The station relays it to
    /// 1.6 clients and never moves anything itself; a rotator controller run
    /// by the owner decides. API 1.6.
    PointRequest {
        /// What to point at, and who asked.
        request: PointRequest,
    },
    /// Ask the station owner to send a CW message or play a recorded one.
    /// The station relays it to 1.7 clients and keys nothing; the app that
    /// sends for the owner takes the PTT lease. API 1.7.
    MessageRequest {
        /// What to send, and who asked.
        request: MessageRequest,
    },
    /// Stop a message request, or every one from the sender. Relayed to 1.7
    /// clients. API 1.7.
    MessageStop {
        /// Which request, and who asked.
        stop: MessageStop,
    },
    /// Give a CW message that waits or is on the air another text. Relayed to
    /// 1.44 clients. API 1.44.
    MessageChange {
        /// Which request, its new text, and who asked.
        change: MessageChange,
    },
    /// Ask the logger to open a contact for the operator to review. The
    /// station relays it to 1.9 clients. Nothing is logged until the operator
    /// saves it in the logger. API 1.9.
    DraftRequest {
        /// The contact to open, and who asked.
        request: DraftRequest,
    },
    /// Ask to borrow the receiver and the rotator for a short time. The
    /// operator answers on the station panel. API 1.10.
    TrackingRequest {
        /// What for, and who asked.
        request: TrackingRequest,
    },
    /// The operator allowed the request. Sent to the asking client only.
    /// API 1.10.
    TrackingGrant {
        /// The lease.
        grant: TrackingGrant,
    },
    /// Tune or point under a lease. API 1.10.
    TrackingStep {
        /// The move.
        step: TrackingStep,
    },
    /// Give the lease back, or take a waiting request back. API 1.10.
    TrackingRelease {
        /// The request the lease came from.
        request_id: String,
    },
    /// The request was refused or the lease is over. Sent to the asking
    /// client only. API 1.10.
    TrackingEnd {
        /// Which, and why.
        end: TrackingEnd,
    },
    /// Where the rotator is. Sent to 1.10 clients on a change. API 1.10.
    RotatorState {
        /// The position.
        state: RotatorState,
    },
    /// A line for the station's history. Relayed to 1.10 clients. API 1.10.
    Activity {
        /// What happened.
        activity: ActivityNotice,
    },
    /// Set the radio's other dial, which the station was told about with
    /// `--second-vfo`. The first one stays selected. API 1.26.
    SetSecond {
        /// Hertz.
        freq_hz: u64,
        /// Mode token. None leaves it.
        mode: Option<String>,
    },
    /// Exchange the radio's two dials. API 1.26.
    SwapDials,
    /// Whether the radio says that it transmits, whoever keyed it. Only while
    /// a tracking lease lasts on an armed station, and at most half a second
    /// late. API 1.24.
    RadioKeyed {
        /// It transmits.
        on: bool,
    },
    /// Which mode reads a signal that an app follows. Relayed to the other 1.22
    /// clients. API 1.22.
    DecoderWanted {
        /// The mode, and what for.
        wanted: DecoderWanted,
    },
    /// A message a decoder program read. Sent to 1.11 clients. API 1.11.
    Decode {
        /// The message.
        decode: DecodeNotice,
    },
    /// What a decoder program is doing. Sent to 1.11 clients on a change.
    /// API 1.11.
    DecoderState {
        /// The program and its state.
        state: DecoderState,
    },
    /// What an app says about its own records, on a change. The station shows
    /// it on its panel and passes it to nobody. API 1.16.
    AppHealth {
        /// Everything it looks after. Empty takes back what it said before.
        items: Vec<HealthItem>,
    },
    /// Where the station is, from its GPS receiver, when the operator turned
    /// that on. Sent to 1.18 clients on this computer after the welcome and on
    /// a change. An app must not pass it on without the operator's consent.
    /// API 1.18.
    StationGrid {
        /// A six-character Maidenhead locator such as `FN31pr`.
        grid: String,
        /// The receiver has a fix now. Without one, this is the last square
        /// that was known.
        fixed: bool,
    },
    /// Whose station this is, as the operator wrote it on the panel. Sent to
    /// 1.28 clients on this computer after the welcome when something is
    /// kept, and on a change. An app offers it, and must not pass it on
    /// without the operator's consent. API 1.28.
    StationIdentity {
        /// Empty when the operator took it back.
        identity: StationIdentity,
    },
    /// Ask the logger who a station is, on a press of the operator. The
    /// station passes it to the logger only. API 1.32.
    LookupRequest {
        /// Which station.
        request: LookupRequest,
    },
    /// What the logger knows. The station gives it to the app that asked
    /// only. API 1.32.
    LookupAnswer {
        /// The answer, or why there is none.
        answer: LookupAnswer,
    },
    /// Ask the logger to show its log or to add a contact (API 1.46). It goes
    /// to the logger alone.
    LogRequest {
        /// What is wanted.
        request: LogRequest,
    },
    /// What the logger says to a [`LogRequest`]. Only the client that asked
    /// gets it.
    LogAnswer {
        /// The answer.
        answer: LogAnswer,
    },
    /// Read the radio's power or set it, on a press of the operator. It never
    /// keys. API 1.33.
    PowerRequest {
        /// To what.
        request: PowerRequest,
    },
    /// What the power is, for the app that asked only. API 1.33.
    PowerAnswer {
        /// The power, or why it is not known.
        answer: PowerAnswer,
    },
    /// Tune the radio, with an answer for this request. It never keys. API
    /// 1.49.
    TuneRequest {
        /// Where to.
        request: TuneRequest,
    },
    /// What became of a [`TuneRequest`], for the app that asked only. API
    /// 1.49.
    TuneAnswer {
        /// The dial and the mode, or why the radio was not tuned.
        answer: TuneAnswer,
    },
    /// Where the audio of this lease's transmissions comes from, until the
    /// lease ends. Sent before the key. It never keys. API 1.49.
    PttAudio {
        /// Client id.
        client: String,
        /// Lease number from the grant.
        lease: u64,
        /// From where.
        audio: TxAudio,
    },
    /// Ask a decoder program to fill in a station to work. The station passes
    /// it to that program only, and never while it transmits. Nothing is
    /// sent on the air. API 1.12.
    DecoderSetup {
        /// Which program and station.
        request: DecoderSetup,
    },
    /// What the program that sends an operator's voice is doing. Relayed to
    /// 1.13 clients. API 1.13.
    VoiceState {
        /// What it does now.
        state: VoiceState,
    },
    /// A piece of an operator's live voice, for the program that sends it.
    /// Relayed to 1.45 clients. API 1.45.
    VoiceSound {
        /// The piece.
        sound: VoiceSound,
    },
    /// What became of a message request, from the app that sends for the
    /// owner. Relayed to 1.35 clients. API 1.35.
    MessageState {
        /// Which request, and how far it got.
        state: MessageState,
    },
    /// The contest the operator works in, from the logger only. Relayed to
    /// 1.36 clients. API 1.36.
    ContestState {
        /// Which contest, and what the entry allows.
        state: ContestState,
    },
    /// The stations to mark on every waterfall, from the logger only. Relayed
    /// to 1.37 clients. API 1.37.
    BandMarkers {
        /// The whole list. It takes the place of the one before.
        list: BandMarkers,
    },
    /// Where a receiver hears a signal, of the stations that the logger lists.
    /// Relayed to the other 1.47 clients. API 1.47.
    SignalsHeard {
        /// The whole list. It takes the place of the one before.
        heard: SignalsHeard,
    },
    /// The operator picked a station in one app. Relayed to the other 1.43
    /// clients. API 1.43.
    StationSelected {
        /// Which one.
        selection: Selection,
    },
    /// Stop the whole station: the transmitter, a turning antenna and tracking.
    /// Any app may ask, since it only ever makes things stop. No message
    /// starts them again: only the operator at the station does. The station
    /// relays it to 1.38 clients, so that an app ends what it does by itself.
    /// API 1.38.
    StationStop {
        /// Who asks. The station fills it in.
        #[serde(default)]
        client: String,
        /// Whose wish it was, such as the name of a device. At most 40
        /// characters, and it may be empty.
        #[serde(default)]
        by: String,
    },
    /// Arm or disarm voice keying (VOX) at that program, from an explicit
    /// action of the operator. The station relays it to 1.13 clients and keys
    /// nothing. API 1.13.
    VoxArm {
        /// On or off, and how it listens.
        arm: VoxArm,
    },
    /// An event from a later API this crate does not know. Never sent.
    #[serde(other)]
    Unknown,
}

impl SuiteEvent {
    /// Whether a reader speaking `api` knows every peer name in this event.
    /// A reader that meets an unknown name fails on the whole frame, so the
    /// station does not send it such an event.
    #[must_use]
    pub fn readable_by(&self, api: ApiVersion) -> bool {
        let known = |peer: &SuitePeer| api.supports(peer.since());
        match self {
            Self::Hello { peer, .. } | Self::Claim { peer, .. } | Self::Release { peer, .. } => {
                known(peer)
            }
            Self::ClaimDenied { owner, peer } => known(owner) && known(peer),
            Self::Dial { source, .. } => known(source),
            Self::RigState { snapshot } => known(&snapshot.owner),
            Self::Spot { spot } => known(&spot.peer),
            Self::Diagnostics { report } => {
                known(&report.rig.owner) && report.clients.iter().all(|c| known(&c.peer))
            }
            _ => true,
        }
    }
}

/// A frame, a hub rule, or a JSON value this crate would not accept.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IpcError {
    /// The bytes are not a frame from this crate.
    #[error("frame is not a Fathom IPC frame")]
    BadMagic,
    /// The version byte is not the one this crate writes.
    #[error("unsupported IPC version {0}")]
    Version(u8),
    /// The length prefix is above [`MAX_FRAME`].
    #[error("frame is {0} bytes; the limit is {max}", max = MAX_FRAME)]
    TooLarge(usize),
    /// The payload was not a [`SuiteEvent`].
    #[error("IPC JSON: {0}")]
    Json(String),
    /// A second peer asked to own the radio.
    #[error("{peer} cannot claim the radio; {owner} already owns it")]
    RadioBusy {
        /// Current owner.
        owner: String,
        /// Who asked.
        peer: String,
    },
    /// A snapshot arrived from a peer that does not own the radio.
    #[error("only the radio owner can publish rig state")]
    NotOwner,
}

impl From<IpcError> for std::io::Error {
    fn from(err: IpcError) -> Self {
        std::io::Error::other(err.to_string())
    }
}
