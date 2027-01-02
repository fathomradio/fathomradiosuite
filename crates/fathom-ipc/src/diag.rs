// SPDX-License-Identifier: GPL-2.0-or-later

//! The station API version, and what the station reports about itself.
//!
//! [`ApiVersion`] is carried in hello and welcome. Peers with the same major
//! version talk; a minor version adds events and fields that an older peer
//! of the same major does not need. A peer that sends no version speaks
//! [`ApiVersion::ORIGINAL`].
//!
//! [`StationReport`] answers [`SuiteEvent::DiagnosticsRequest`](crate::SuiteEvent::DiagnosticsRequest).
//! [`StationReport::redacted`] is the form for a support bundle.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{
    AudioMeta, HealthItem, PointingReport, RigSnapshot, RotatorState, SuitePeer, TrackingReport,
};

/// Version of the station API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ApiVersion {
    /// Changes when an older peer could misread the protocol.
    pub major: u16,
    /// Changes when events or fields are added.
    pub minor: u16,
}

impl ApiVersion {
    /// What this crate speaks.
    ///
    /// 1.1 adds [`SuiteEvent::CatHealth`](crate::SuiteEvent::CatHealth),
    /// [`SuiteEvent::DiagnosticsRequest`](crate::SuiteEvent::DiagnosticsRequest)
    /// and [`SuiteEvent::Diagnostics`](crate::SuiteEvent::Diagnostics).
    /// 1.2 adds `event_id` and `utc_ms` to spots and contacts.
    /// 1.3 adds [`SuiteEvent::MapObservation`](crate::SuiteEvent::MapObservation).
    /// 1.4 adds the peers [`SuitePeer::FathomSatellite`] and [`SuitePeer::FathomSdr`].
    /// 1.5 adds `path` and `footprint_km` to map observations.
    /// 1.6 adds [`SuiteEvent::PointRequest`](crate::SuiteEvent::PointRequest).
    /// 1.7 adds [`SuiteEvent::MessageRequest`](crate::SuiteEvent::MessageRequest)
    /// and [`SuiteEvent::MessageStop`](crate::SuiteEvent::MessageStop).
    /// 1.8 adds [`StationReport::clock`].
    /// 1.9 adds [`SuiteEvent::DraftRequest`](crate::SuiteEvent::DraftRequest).
    /// 1.10 adds the tracking lease ([`crate::tracking`]),
    /// [`SuiteEvent::RotatorState`](crate::SuiteEvent::RotatorState),
    /// [`SuiteEvent::Activity`](crate::SuiteEvent::Activity), and
    /// [`StationReport::tracking`] and [`StationReport::rotator`].
    /// 1.11 adds [`SuiteEvent::Decode`](crate::SuiteEvent::Decode) and
    /// [`SuiteEvent::DecoderState`](crate::SuiteEvent::DecoderState).
    /// 1.12 adds [`SuiteEvent::DecoderSetup`](crate::SuiteEvent::DecoderSetup).
    /// 1.13 adds [`SuiteEvent::VoiceState`](crate::SuiteEvent::VoiceState) and
    /// [`SuiteEvent::VoxArm`](crate::SuiteEvent::VoxArm).
    /// 1.14 adds the uplink to the tracking lease
    /// ([`TrackingRequest::uplink`](crate::TrackingRequest::uplink)).
    /// 1.15 lets an app send its own decodes and decoder state.
    /// 1.16 adds [`SuiteEvent::AppHealth`](crate::SuiteEvent::AppHealth) and
    /// the station's setup.
    ///
    /// 1.17 adds [`StationReport::tx_stopped`].
    /// 1.18 adds [`SuiteEvent::StationGrid`](crate::SuiteEvent::StationGrid).
    /// 1.19 adds [`StationReport::pointing`].
    /// 1.20 adds [`StationReport::forwards`].
    /// 1.21 adds [`StationReport::decoders`] and [`StationReport::events`].
    /// 1.22 adds [`SuiteEvent::DecoderWanted`](crate::SuiteEvent::DecoderWanted).
    /// 1.23 adds the peer [`SuitePeer::Plugin`].
    /// 1.24 adds [`SuiteEvent::RadioKeyed`](crate::SuiteEvent::RadioKeyed).
    /// 1.25 adds [`StationReport::radios`].
    /// 1.26 adds [`StationReport::second`],
    /// [`SuiteEvent::SetSecond`](crate::SuiteEvent::SetSecond) and
    /// [`SuiteEvent::SwapDials`](crate::SuiteEvent::SwapDials).
    /// 1.27 adds [`VoxArm::by_hand`](crate::VoxArm::by_hand) and
    /// [`VoiceState::takes_hand`](crate::VoiceState::takes_hand).
    /// 1.28 adds
    /// [`SuiteEvent::StationIdentity`](crate::SuiteEvent::StationIdentity).
    /// 1.29 adds [`StationReport::extras`]. 1.30 adds
    /// [`EventKind::Activity`] and [`EventKind::ActivityFailed`]. 1.31 adds
    /// [`ClockReport::broadcast`]. 1.32 adds
    /// [`SuiteEvent::LookupRequest`](crate::SuiteEvent::LookupRequest) and
    /// [`SuiteEvent::LookupAnswer`](crate::SuiteEvent::LookupAnswer). 1.33 adds
    /// [`SuiteEvent::PowerRequest`](crate::SuiteEvent::PowerRequest) and
    /// [`SuiteEvent::PowerAnswer`](crate::SuiteEvent::PowerAnswer). 1.34 adds
    /// [`StationReport::interlocks`]. 1.35 adds
    /// [`SuiteEvent::MessageState`](crate::SuiteEvent::MessageState). 1.36 adds
    /// [`SuiteEvent::ContestState`](crate::SuiteEvent::ContestState) and the
    /// exchanges of a [`DraftRequest`](crate::DraftRequest). 1.37 adds
    /// [`SuiteEvent::BandMarkers`](crate::SuiteEvent::BandMarkers). 1.38 adds
    /// [`SuiteEvent::StationStop`](crate::SuiteEvent::StationStop). 1.39 adds
    /// [`MessageKind::Digital`](crate::MessageKind::Digital). 1.49 adds
    /// [`SuiteEvent::TuneRequest`](crate::SuiteEvent::TuneRequest),
    /// [`SuiteEvent::TuneAnswer`](crate::SuiteEvent::TuneAnswer),
    /// [`SuiteEvent::PttAudio`](crate::SuiteEvent::PttAudio) and
    /// [`RigSnapshot::cw_pitch_hz`](crate::RigSnapshot::cw_pitch_hz). 1.48 adds the
    /// mode of a [`MessageRequest`](crate::MessageRequest) and
    /// [`VoiceState::takes_parts`](crate::VoiceState::takes_parts). 1.43
    /// adds [`SuiteEvent::StationSelected`](crate::SuiteEvent::StationSelected)
    /// and the theme and units of
    /// [`StationIdentity`](crate::StationIdentity). 1.42
    /// adds [`StationReport::amplifier`] and [`RadioExtras::tuner`]. 1.41
    /// adds [`RadioExtras::can`]. 1.40 adds
    /// [`StationReport::meters`], [`EventKind::RuleDone`] and
    /// [`EventKind::RuleStopped`].
    pub const CURRENT: Self = Self {
        major: 1,
        minor: 49,
    };

    /// What a peer speaks when its hello or welcome carries no version.
    pub const ORIGINAL: Self = Self { major: 1, minor: 0 };

    /// The first version with CAT health and diagnostics.
    pub const DIAGNOSTICS: Self = Self { major: 1, minor: 1 };

    /// The first version whose spots and contacts carry `event_id` and `utc_ms`.
    pub const EVENT_IDS: Self = Self { major: 1, minor: 2 };

    /// The first version with map observations.
    pub const MAP: Self = Self { major: 1, minor: 3 };

    /// The first version that knows the Satellite and SDR peer names.
    pub const PEERS: Self = Self { major: 1, minor: 4 };

    /// The first version whose map observations carry a path and footprint.
    pub const SHAPES: Self = Self { major: 1, minor: 5 };

    /// The first version with antenna pointing requests.
    pub const POINTING: Self = Self { major: 1, minor: 6 };

    /// The first version with CW and voice message requests.
    pub const MESSAGES: Self = Self { major: 1, minor: 7 };

    /// The first version that says what became of a message request.
    pub const MESSAGE_STATE: Self = Self {
        major: 1,
        minor: 35,
    };

    /// The first version with the operator's contest.
    pub const CONTEST: Self = Self {
        major: 1,
        minor: 36,
    };

    /// The first version that tells where a receiver hears a signal.
    pub const SIGNALS: Self = Self {
        major: 1,
        minor: 47,
    };

    /// The first version with stations to mark on every waterfall.
    pub const BAND_MARKERS: Self = Self {
        major: 1,
        minor: 37,
    };

    /// The first version with message requests for a digital mode.
    pub const DIGITAL_MESSAGES: Self = Self {
        major: 1,
        minor: 39,
    };

    /// The first version whose digital message requests name their mode.
    pub const MESSAGE_MODE: Self = Self {
        major: 1,
        minor: 48,
    };

    /// The first version in which an app can stop the whole station.
    pub const STATION_STOP: Self = Self {
        major: 1,
        minor: 38,
    };

    /// The first version that passes on the live voice of a device.
    pub const VOICE_SOUND: Self = Self {
        major: 1,
        minor: 45,
    };

    /// The first version that changes a message on the air.
    pub const MESSAGE_CHANGE: Self = Self {
        major: 1,
        minor: 44,
    };

    /// The first version that says which station the operator picked.
    pub const SELECTIONS: Self = Self {
        major: 1,
        minor: 43,
    };

    /// The first version with contact draft requests.
    pub const DRAFTS: Self = Self { major: 1, minor: 9 };

    /// The first version with the tracking lease and the rotator's position.
    pub const TRACKING: Self = Self {
        major: 1,
        minor: 10,
    };

    /// The first version whose tracking lease can have an uplink.
    pub const UPLINK: Self = Self {
        major: 1,
        minor: 14,
    };

    /// The first version that says which mode reads a signal.
    pub const DECODER_WANTED: Self = Self {
        major: 1,
        minor: 22,
    };

    /// The first version that says whose station this is.
    pub const IDENTITY: Self = Self {
        major: 1,
        minor: 28,
    };

    /// The first version with tuning requests, the data input and the CW pitch.
    pub const TUNING: Self = Self {
        major: 1,
        minor: 49,
    };

    /// The first version that reads and sets the radio's power.
    pub const POWER: Self = Self {
        major: 1,
        minor: 33,
    };

    /// The first version that asks the logger for its log.
    pub const LOGBOOK: Self = Self {
        major: 1,
        minor: 46,
    };

    /// The first version that passes lookups to the logger.
    pub const LOOKUPS: Self = Self {
        major: 1,
        minor: 32,
    };

    /// First version with [`SuiteEvent::RadioKeyed`](crate::SuiteEvent::RadioKeyed).
    pub const RADIO_KEYED: Self = Self {
        major: 1,
        minor: 24,
    };

    /// First version that knows [`SuitePeer::Plugin`].
    pub const PLUGINS: Self = Self {
        major: 1,
        minor: 23,
    };

    /// The first version with activity notices.
    pub const ACTIVITY: Self = Self {
        major: 1,
        minor: 10,
    };

    /// The first version with decoder text and state.
    pub const DECODES: Self = Self {
        major: 1,
        minor: 11,
    };

    /// The first version that takes decodes from an app.
    pub const APP_DECODES: Self = Self {
        major: 1,
        minor: 15,
    };

    /// The first version that can fill in a decoder program.
    pub const DECODER_SETUP: Self = Self {
        major: 1,
        minor: 12,
    };

    /// The first version with the voice sender's state and voice keying.
    pub const VOICE: Self = Self {
        major: 1,
        minor: 13,
    };

    /// The first version that takes what an app says about its records.
    pub const APP_HEALTH: Self = Self {
        major: 1,
        minor: 16,
    };

    /// The first version that tells the station's grid square.
    pub const GRID: Self = Self {
        major: 1,
        minor: 18,
    };

    /// The first version with the radio's second dial.
    pub const SECOND: Self = Self {
        major: 1,
        minor: 26,
    };

    /// `major.minor`.
    #[must_use]
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Whether a peer speaking `other` can talk to one speaking `self`.
    #[must_use]
    pub fn compatible_with(self, other: Self) -> bool {
        self.major == other.major
    }

    /// Whether a peer speaking `self` understands what `feature` added.
    #[must_use]
    pub fn supports(self, feature: Self) -> bool {
        self.major == feature.major && self.minor >= feature.minor
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Whether the station hears from the radio.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatHealth {
    /// Short radio name, such as `rigctld` or `none`.
    pub radio: String,
    /// The last poll was answered.
    pub answering: bool,
    /// Milliseconds since the radio last answered a poll. None if it never has.
    pub last_answer_ms: Option<u64>,
    /// The dial and mode are older than the station trusts. A logger should
    /// not fill a new contact from them.
    pub stale: bool,
}

impl Default for CatHealth {
    fn default() -> Self {
        Self {
            radio: "none".into(),
            answering: false,
            last_answer_ms: None,
            stale: true,
        }
    }
}

/// The transmit lease, when one is held.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseReport {
    /// Client id that holds it.
    pub client: String,
    /// Lease number.
    pub lease: u64,
    /// The transmitter is keyed.
    pub keyed: bool,
}

/// One connected client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientReport {
    /// Client id from its hello.
    pub client: String,
    /// Which application.
    pub peer: SuitePeer,
    /// Its version string.
    pub version: String,
    /// The API it speaks.
    pub api: ApiVersion,
    /// What it says about its own records. Empty before 1.16.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub health: Vec<HealthItem>,
}

/// What the operator says this station is made of. Only names, for people.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupReport {
    /// The setup's name, when it was started from a saved one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The antenna.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub antenna: String,
    /// The amplifier.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amplifier: String,
}

/// What the station knows about itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StationReport {
    /// API the station speaks.
    pub api: ApiVersion,
    /// Station version string.
    pub version: String,
    /// Milliseconds since the station started.
    pub uptime_ms: u64,
    /// The station may key the radio. False in passive receive.
    pub armed: bool,
    /// Longest key before the watchdog unkeys, in milliseconds.
    pub max_key_ms: u64,
    /// Keys the watchdog has ended.
    pub watchdog_trips: u64,
    /// Why the radio is or is not open.
    pub radio_reason: String,
    /// The CAT link.
    pub cat: CatHealth,
    /// Last dial and mode read or set.
    pub rig: RigSnapshot,
    /// The transmit lease.
    pub lease: Option<LeaseReport>,
    /// Connected clients, the asking one included.
    pub clients: Vec<ClientReport>,
    /// Open audio streams.
    pub audio: Vec<AudioMeta>,
    /// Why audio is not open, when it was asked for.
    pub audio_fault: Option<String>,
    /// The station's clock against a reference, when one is configured.
    /// Absent before 1.8 and when the station has no reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ClockReport>,
    /// The tracking lease, or the request that waits for the operator.
    /// Absent before 1.10 and when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking: Option<TrackingReport>,
    /// Where the rotator is. Absent before 1.10 and when the station has none
    /// or it never answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotator: Option<RotatorState>,
    /// The pointing request that waits for the operator, or the turn it
    /// became. Absent before 1.19 and when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointing: Option<PointingReport>,
    /// The setup it was started with. Absent before 1.16 and when unnamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<SetupReport>,
    /// The operator stopped transmitting and has not allowed it again. Absent
    /// before 1.17.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tx_stopped: bool,
    /// Where decoder reports are passed on to. Absent before 1.20 and when
    /// nowhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<ForwardReport>,
    /// The decoder programs and apps that said what they do. Absent before
    /// 1.21 and when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decoders: Vec<DecoderReport>,
    /// What changed lately, newest first. Absent before 1.21.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<StationEvent>,
    /// The radios on this computer that share one operator, in the order
    /// that the operator chose. Absent before 1.25 and when this station
    /// joined none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radios: Vec<RadioReport>,
    /// The radio's other dial. Absent before 1.26 and when the station was
    /// not told about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<SecondDial>,
    /// The meter, the clarifier and the antenna. Absent before 1.29, and
    /// when nothing was read for some seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extras: Option<RadioExtras>,
    /// The wires that must say yes before the station keys. Absent before
    /// 1.34 and when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interlocks: Vec<InterlockReport>,
    /// What the radio's other meters said (station API 1.40). Absent when
    /// nobody looked in the last seconds or the radio has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meters: Option<RadioMeters>,
    /// The amplifier that the station controls (station API 1.42).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amplifier: Option<AmplifierReport>,
}

/// A power amplifier on the station's ampctld (station API 1.42).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmplifierReport {
    /// `off`, `on`, `standby`, `operate` or `unknown`. Empty while it does
    /// not answer.
    pub state: String,
    /// Forward power in watts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_w: Option<u32>,
    /// The standing wave ratio times a hundred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swr_hundredths: Option<u32>,
    /// What it says is wrong, in its own words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fault: String,
    /// What the station could not do with it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// Meters of the radio (station API 1.40). Each is absent when the radio does
/// not have it or did not measure. SWR and power are read only while the
/// station transmits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RadioMeters {
    /// The standing wave ratio times a hundred: 150 is 1.5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swr_hundredths: Option<u32>,
    /// Transmit power in watts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_w: Option<u32>,
    /// The radio's supply in millivolts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supply_mv: Option<u32>,
    /// Degrees Celsius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature_c: Option<i32>,
}

/// An amplifier, a relay or another computer that is wired to the station
/// and can keep it from transmitting (station API 1.34).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterlockReport {
    /// What the operator calls it.
    pub name: String,
    /// It lets the station transmit.
    pub ready: bool,
    /// Why not.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// More of what the radio shows (station API 1.29). It is read only while
/// somebody looks at the station panel or the station steps through
/// frequencies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RadioExtras {
    /// Decibels over S9. Below it, the number is negative.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal_db: Option<i32>,
    /// How far the receiver is off the dial, in hertz. Zero is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rit_hz: Option<i32>,
    /// The antenna in use, by the operator's name for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antenna: Option<String>,
    /// The antennas that can be chosen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub antennas: Vec<String>,
    /// Whether the antenna tuner of the radio is in the line, from station
    /// API 1.42. None when the radio does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tuner: Option<bool>,
    /// What the radio can do, from station API 1.41. None until it was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can: Option<RadioAbilities>,
}

/// What the control program of a radio says that it can do (station API
/// 1.41). The words are Hamlib's, such as `SWR`, `RFPOWER` and `TUNER`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RadioAbilities {
    /// Levels and meters that it tells.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tells: Vec<String>,
    /// Levels that can be set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    /// Functions that can be switched on and off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub switches: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<String>,
}

/// The other dial of the radio (station API 1.26), such as VFO B or the sub
/// receiver.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondDial {
    /// Its VFO, as the operator named it.
    pub vfo: String,
    /// Zero until it was read.
    pub freq_hz: u64,
    /// Empty when the radio does not tell it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// The operator selected it on the radio, so the first dial is this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
    /// How long ago it was read, in milliseconds. It is not read while the
    /// radio transmits or an app holds the transmitter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_ms: Option<u64>,
    /// Why it cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// What one of several radios does (station API 1.25).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RadioState {
    /// Its station does not run.
    #[default]
    Off,
    /// Its station runs. The radio does not answer.
    Quiet,
    /// It receives.
    Receives,
    /// It transmits for an app.
    Transmits,
    /// Its station ended while it transmitted. Nobody knows whether it still
    /// does, so no other radio may transmit until the operator has looked.
    Unsure,
    /// Something a newer station knows.
    #[serde(other)]
    Other,
}

/// One of several radios on this computer (station API 1.25).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioReport {
    /// What the operator calls it.
    pub name: String,
    /// It is the radio of the station that reports.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub this: bool,
    /// What it does.
    pub state: RadioState,
    /// The dial. Zero when it is not known.
    #[serde(default)]
    pub freq_hz: u64,
    /// The mode.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// Its station may key it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub armed: bool,
    /// It may transmit beside another one that may as well.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub together: bool,
    /// The antennas, amplifiers and other things that it shares.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shares: Vec<String>,
    /// The radio whose dial it follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// Following waits, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
    /// How many decoders it has.
    #[serde(default)]
    pub decoders: usize,
    /// How long ago one of them last read a message, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_ms: Option<u64>,
    /// Where apps reach its station. Loopback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station: Option<std::net::SocketAddr>,
    /// Where its panel is. Loopback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<std::net::SocketAddr>,
}

/// One decoder program or app that decodes (station API 1.21).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecoderReport {
    /// Its name, as in `decoder_state`.
    pub program: String,
    /// Its dial, or 0 when it did not say.
    pub dial_hz: u64,
    /// Its mode.
    pub mode: String,
    /// It said that it transmits now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transmitting: bool,
    /// It said that it will transmit in its next turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tx_enabled: bool,
    /// How long ago it was last heard, in milliseconds.
    pub heard_ms: u64,
    /// How long ago it last read a message. None while it has read none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_ms: Option<u64>,
}

/// What can change at a station (API 1.21). A reader that does not know a
/// word gets [`EventKind::Other`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// An app connected.
    AppJoined,
    /// An app went away.
    AppLeft,
    /// The radio stopped answering.
    RadioLost,
    /// The radio answers.
    RadioBack,
    /// An app was given the transmitter.
    TransmitBegan,
    /// It gave it back, or lost it.
    TransmitEnded,
    /// The time limit ended a key.
    Watchdog,
    /// The operator stopped transmitting.
    TransmitStopped,
    /// The operator allowed it again.
    TransmitAllowed,
    /// A decoder program was heard.
    DecoderFound,
    /// It closed or was not heard any more.
    DecoderGone,
    /// The station's audio failed.
    AudioFault,
    /// The clock reference is too old to go by.
    ClockLost,
    /// The clock reference is there.
    ClockBack,
    /// Copies for another program cannot be sent.
    CopiesFailed,
    /// An app follows a satellite with the receiver or the antenna.
    TrackingBegan,
    /// It ended.
    TrackingEnded,
    /// A key was refused or ended because of another radio or an interlock.
    RadioInTheWay,
    /// The antenna turns because the operator asked.
    AntennaTurns,
    /// It stopped.
    AntennaStopped,
    /// An app sent an `activity` line, such as an upload or an alert (API
    /// 1.30). The line is in `name`.
    Activity,
    /// The same for something that failed (API 1.30).
    ActivityFailed,
    /// A rule of the operator chose an antenna or a power, or noticed a meter
    /// (API 1.40). What it did is in `name`.
    RuleDone,
    /// A rule stopped transmitting (API 1.40).
    RuleStopped,
    /// Something a newer station knows.
    #[default]
    #[serde(other)]
    Other,
}

/// One change at the station (API 1.21).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationEvent {
    /// What happened.
    pub kind: EventKind,
    /// How long ago, in milliseconds.
    pub ago_ms: u64,
    /// The app, when it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<SuitePeer>,
    /// The decoder program or destination, when it is about one, or the line
    /// of an app.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// A program or display that gets copies of what decoders say (station API
/// 1.20).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardReport {
    /// What the operator calls it.
    pub name: String,
    /// Its address and port.
    pub addr: String,
    /// Datagrams sent.
    pub sent: u64,
    /// How long ago the last one was, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ms: Option<u64>,
    /// Why the last one was not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Where the station's clock reference comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockSource {
    /// No reference: the computer's own clock is all there is.
    #[default]
    System,
    /// Time sentences from a GPS receiver.
    Gps,
    /// An offset the operator entered.
    Manual,
}

/// The station's clock against its reference.
///
/// It never carries a position. A GPS receiver's latitude and longitude are
/// not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockReport {
    /// Where the reference comes from.
    pub source: ClockSource,
    /// Reference time minus the computer's clock, in milliseconds. Positive
    /// means the computer is behind. `None` until the reference has given
    /// a time.
    pub offset_ms: Option<i64>,
    /// How sure the offset is, in milliseconds either way.
    pub uncertainty_ms: Option<u64>,
    /// Milliseconds since the reference last gave a valid time.
    pub age_ms: Option<u64>,
    /// The reference has not given a valid time for too long. The offset
    /// shown is the last one known.
    pub stale: bool,
    /// The transmitters whose time code is read, from 1.31. `source` is then
    /// [`ClockSource::System`], because an older app cannot read a report
    /// with a source it does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<String>,
    /// Satellites the receiver reports using, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub satellites: Option<u8>,
    /// What the operator should know, such as why there is no time yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl StationReport {
    /// The report with what could identify the machine or the operator
    /// taken out: client ids become `{peer}-{n}`, audio device names and
    /// the radio's open reason (which can carry an address or a device
    /// path) are dropped. Versions, timings and states stay.
    #[must_use]
    pub fn redacted(&self) -> Self {
        let mut names: HashMap<String, String> = HashMap::new();
        let mut counts: HashMap<SuitePeer, usize> = HashMap::new();
        let mut name_for = |client: &str, peer: Option<SuitePeer>| -> String {
            if let Some(name) = names.get(client) {
                return name.clone();
            }
            let name = match peer {
                Some(peer) => {
                    let n = counts.entry(peer).or_insert(0);
                    *n += 1;
                    format!("{}-{n}", peer.as_str())
                }
                None => format!("client-{}", names.len() + 1),
            };
            names.insert(client.to_string(), name.clone());
            name
        };
        let clients: Vec<ClientReport> = self
            .clients
            .iter()
            .map(|c| ClientReport {
                client: name_for(&c.client, Some(c.peer)),
                // What is wrong can name a file or an account.
                health: c
                    .health
                    .iter()
                    .map(|item| HealthItem {
                        problem: if item.problem.is_empty() {
                            String::new()
                        } else {
                            "(redacted)".into()
                        },
                        ..item.clone()
                    })
                    .collect(),
                ..c.clone()
            })
            .collect();
        let lease = self.lease.as_ref().map(|l| LeaseReport {
            client: name_for(&l.client, None),
            ..l.clone()
        });
        let tracking = self.tracking.as_ref().map(|t| TrackingReport {
            client: name_for(&t.client, None),
            target: "(redacted)".into(),
            ..t.clone()
        });
        let pointing = self.pointing.as_ref().map(|p| PointingReport {
            client: name_for(&p.client, None),
            target: "(redacted)".into(),
            // Bearings to known stations tell where this one is.
            azimuth_deg: 0.0,
            to: None,
            ..p.clone()
        });
        let audio = self
            .audio
            .iter()
            .map(|a| AudioMeta {
                device: "(redacted)".into(),
                ..a.clone()
            })
            .collect();
        // The antennas have the names that the operator gave them.
        let extras = self.extras.as_ref().map(|x| RadioExtras {
            antenna: x.antenna.as_ref().map(|_| "(redacted)".into()),
            antennas: Vec::new(),
            ..x.clone()
        });
        let interlocks = self.interlocks.iter().enumerate();
        Self {
            extras,
            interlocks: interlocks
                .map(|(n, wire)| InterlockReport {
                    name: format!("interlock-{}", n + 1),
                    ready: wire.ready,
                    why: String::new(),
                })
                .collect(),
            radio_reason: self.cat.radio.clone(),
            audio_fault: self.audio_fault.as_ref().map(|_| "(redacted)".into()),
            // The note can name the receiver's device path.
            clock: self.clock.as_ref().map(|clock| ClockReport {
                note: clock.note.as_ref().map(|_| "(redacted)".into()),
                ..clock.clone()
            }),
            clients,
            lease,
            tracking,
            pointing,
            forwards: self
                .forwards
                .iter()
                .map(|f| ForwardReport {
                    name: "(redacted)".into(),
                    addr: "(redacted)".into(),
                    ..f.clone()
                })
                .collect(),
            // A program can carry a name the operator gave it.
            decoders: self
                .decoders
                .iter()
                .map(|d| DecoderReport {
                    program: "(redacted)".into(),
                    ..d.clone()
                })
                .collect(),
            events: self
                .events
                .iter()
                .map(|e| StationEvent {
                    name: String::new(),
                    ..e.clone()
                })
                .collect(),
            radios: self
                .radios
                .iter()
                .enumerate()
                .map(|(n, r)| RadioReport {
                    name: format!("radio-{}", n + 1),
                    shares: r.shares.iter().map(|_| "(redacted)".into()).collect(),
                    follows: r.follows.as_ref().map(|_| "(redacted)".into()),
                    paused: r.paused.as_ref().map(|_| "(redacted)".into()),
                    station: None,
                    panel: None,
                    ..r.clone()
                })
                .collect(),
            audio,
            setup: None,
            tx_stopped: false,
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AudioDirection;

    fn report() -> StationReport {
        StationReport {
            api: ApiVersion::CURRENT,
            version: "0.1.0".into(),
            uptime_ms: 5_000,
            armed: true,
            max_key_ms: 120_000,
            watchdog_trips: 0,
            radio_reason: "rigctld at 127.0.0.1:4532".into(),
            cat: CatHealth {
                radio: "rigctld".into(),
                answering: true,
                last_answer_ms: Some(120),
                stale: false,
            },
            rig: RigSnapshot::default(),
            lease: Some(LeaseReport {
                client: "shack-pc-modem-tx".into(),
                lease: 3,
                keyed: false,
            }),
            clients: vec![
                ClientReport {
                    client: "shack-pc-logger".into(),
                    peer: SuitePeer::FathomLogger,
                    version: "0.1.0".into(),
                    api: ApiVersion::ORIGINAL,
                    health: vec![HealthItem {
                        kind: "backup".into(),
                        waiting: 3,
                        problem: "/home/n0call/logs is full".into(),
                        ..HealthItem::default()
                    }],
                },
                ClientReport {
                    client: "shack-pc-modem-tx".into(),
                    peer: SuitePeer::FathomModem,
                    version: "0.2.0".into(),
                    api: ApiVersion::CURRENT,
                    health: Vec::new(),
                },
            ],
            audio: vec![AudioMeta {
                device: "USB Audio CODEC serial 0042".into(),
                direction: AudioDirection::Capture,
                sample_rate_hz: 48_000,
                channels: 1,
                sample_format: "f32".into(),
            }],
            audio_fault: None,
            clock: Some(ClockReport {
                source: ClockSource::Gps,
                offset_ms: Some(-240),
                uncertainty_ms: Some(500),
                age_ms: Some(800),
                stale: false,
                satellites: Some(7),
                note: Some("NMEA on /dev/ttyACM0 without PPS".into()),
                broadcast: None,
            }),
            tracking: Some(TrackingReport {
                client: "shack-pc-logger".into(),
                target: "RS-44".into(),
                lease: 7,
                granted: true,
                ..TrackingReport::default()
            }),
            rotator: None,
            pointing: None,
            tx_stopped: true,
            forwards: vec![ForwardReport {
                name: "Hall display".into(),
                addr: "192.168.1.30:2237".into(),
                sent: 4,
                ..ForwardReport::default()
            }],
            decoders: vec![DecoderReport {
                program: "WSJT-X - n0call".into(),
                ..DecoderReport::default()
            }],
            events: vec![StationEvent {
                kind: EventKind::DecoderFound,
                name: "WSJT-X - n0call".into(),
                ..StationEvent::default()
            }],
            setup: Some(SetupReport {
                name: "n0call shack".into(),
                ..SetupReport::default()
            }),
            radios: vec![RadioReport {
                name: "n0call second".into(),
                shares: vec!["n0call tower".into()],
                follows: Some("n0call main".into()),
                panel: Some("127.0.0.1:7319".parse().unwrap()),
                ..RadioReport::default()
            }],
            interlocks: vec![InterlockReport {
                name: "Barn amplifier".into(),
                ready: false,
                why: "Barn amplifier is not ready".into(),
            }],
            meters: None,
            amplifier: None,
            extras: Some(RadioExtras {
                signal_db: Some(-12),
                rit_hz: Some(50),
                antenna: Some("Hill beam".into()),
                antennas: vec!["Hill beam".into(), "Vertical".into()],
                tuner: None,
                can: None,
            }),
            second: Some(SecondDial {
                vfo: "VFOB".into(),
                freq_hz: 7_030_000,
                ..SecondDial::default()
            }),
        }
    }

    #[test]
    fn versions_with_one_major_are_compatible() {
        let current = ApiVersion::CURRENT;
        assert!(current.compatible_with(ApiVersion::ORIGINAL));
        assert!(!current.compatible_with(ApiVersion::new(2, 0)));
        assert!(current.supports(ApiVersion::DIAGNOSTICS));
        assert!(!ApiVersion::ORIGINAL.supports(ApiVersion::DIAGNOSTICS));
        assert!(!ApiVersion::new(2, 5).supports(ApiVersion::DIAGNOSTICS));
        assert_eq!(current.to_string(), "1.49");
    }

    #[test]
    fn a_redacted_report_keeps_states_and_drops_names() {
        let full = report();
        let red = full.redacted();
        let json = serde_json::to_string(&red).unwrap();
        for secret in [
            "shack-pc",
            "127.0.0.1",
            "4532",
            "serial 0042",
            "USB Audio",
            "ttyACM0",
            "RS-44",
            "Hall display",
            "192.168.1.30",
            "Hill beam",
        ] {
            assert!(!json.contains(secret), "{secret} in {json}");
        }
        assert_eq!(red.clients[0].client, "fathomlogger-1");
        assert_eq!(red.clients[1].client, "fathommodem-1");
        // The lease holder keeps the same label as its client entry.
        assert_eq!(red.lease.as_ref().unwrap().client, "fathommodem-1");
        assert_eq!(red.tracking.as_ref().unwrap().client, "fathomlogger-1");
        assert_eq!(red.radio_reason, "rigctld");
        assert_eq!(red.cat, full.cat);
        assert_eq!(red.clients[1].version, "0.2.0");
        assert_eq!(red.audio[0].sample_rate_hz, 48_000);
        assert_eq!(red.interlocks[0].name, "interlock-1");
        assert_eq!(red.extras.unwrap().signal_db, Some(-12));
    }

    #[test]
    fn the_clock_keeps_its_numbers_when_redacted_and_is_optional() {
        let red = report().redacted();
        let clock = red.clock.unwrap();
        assert_eq!(clock.offset_ms, Some(-240));
        assert_eq!(clock.source, ClockSource::Gps);
        assert_eq!(clock.satellites, Some(7));

        let mut old = serde_json::to_value(report()).unwrap();
        old.as_object_mut().unwrap().remove("clock");
        let parsed: StationReport = serde_json::from_value(old).unwrap();
        assert_eq!(parsed.clock, None);
        let json = serde_json::to_string(&parsed).unwrap();
        assert!(!json.contains("clock"), "{json}");
        let manual = serde_json::to_string(&ClockSource::Manual).unwrap();
        assert_eq!(manual, "\"manual\"");
    }
}
