// SPDX-License-Identifier: GPL-2.0-or-later

//! One station as the host sees it.
//!
//! An [`Engine`] joins the link layer's [`Station`] with broadcast
//! transmission and reception, and offers the operations every host
//! interface needs: open a session and exchange data both ways in it,
//! send data to a station in a session of its own, send a short
//! message (a datagram) or a file to everyone, listen or not, and
//! abort. What happens comes back as [`HostEvent`]s.
//!
//! # Sessions
//!
//! [`Engine::connect`] opens a session that stays up until
//! [`Engine::disconnect`]: data from [`Engine::write`] goes out as one
//! stream, and the other station's data comes back in
//! [`HostEvent::Received`] as it arrives, whichever station called.
//! [`Engine::send`] adds to the session if one is up with that station,
//! and otherwise calls it, sends the data and ends the session once
//! everything queued at both ends has gone through.
//!
//! Like the station, the engine is driven from outside with a clock in
//! milliseconds and never keys a radio: [`Engine::poll`] returns the
//! over to send when the channel is clear, [`Engine::receive`] takes
//! the frames heard in an over, and [`Engine::wake_ms`] says when to
//! poll next. Requests queue and run one at a time, in order, whenever
//! no session is under way.
//!
//! # Datagrams
//!
//! A datagram is one short message in one datagram frame, sent
//! [`EngineConfig::datagram_copies`] times in a row. Every station hears
//! it; the engine passes it on only when it is meant for everyone or
//! for this station, once however many copies arrive, and never
//! acknowledges it. It suits short messages between programs, such as
//! moves in a game, where a session handshake would cost more air time
//! than the message. A port number tells programs' messages apart.

use std::collections::VecDeque;

use fathommodem_broadcast::{CheckpointError, Completed, ReceivedFile, SigningKey};
use fathommodem_link::{
    Callsign, Checkpoint as SessionCheckpoint, CodewordDecoder, Datagram, Event, FailReason,
    LinkError, LinkStats, SessionMark, Station, StationConfig, TxFrame,
};
use fathommodem_phy::{tx, Profile, ProfileId, RxFrame, AUDIO_RATE};

use crate::broadcast::{
    datagram_over, BroadcastError, BroadcastFormat, BroadcastReceiver, BroadcastRequest,
    BroadcastRxStats, FrameCodes, OutgoingBroadcast,
};
use crate::transfer::{broadcast_id, Direction, Peer, Transfer, TransferKind, TransferState};

pub use crate::broadcast::MAX_DATAGRAM;

/// Caller's label for a request, returned with the events it causes.
pub type Tag = u64;

/// How long a datagram is remembered, so later copies of it are not
/// passed on again, in milliseconds.
const DATAGRAM_MEMORY_MS: u64 = 10_000;

/// Default [`EngineConfig::max_over_ms`]: under the 45 s a transmitter is
/// kept keyed by default, with room for switching over.
pub const DEFAULT_MAX_OVER_MS: u64 = 42_000;

/// Largest session transfer, in bytes.
pub const MAX_SESSION: usize = fathommodem_link::station::MAX_TRANSFER_BYTES;

/// Where a session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// No session.
    Idle,
    /// Calling a station.
    Connecting,
    /// In a session.
    Connected,
    /// Ending a session once everything queued has gone through.
    Disconnecting,
}

impl LinkState {
    /// The state as an upper-case word.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Connecting => "CONNECTING",
            Self::Connected => "CONNECTED",
            Self::Disconnecting => "DISCONNECTING",
        }
    }
}

/// Who a datagram is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addressee {
    /// Every station.
    All,
    /// One station.
    Station(Callsign),
}

impl Addressee {
    /// The address as text: `*` or the callsign.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::All => "*",
            Self::Station(call) => call.as_str(),
        }
    }

    /// Parse `*` or a callsign.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.trim() == "*" {
            Some(Self::All)
        } else {
            Callsign::new(text).ok().map(Self::Station)
        }
    }
}

/// The ID of a session that can be resumed: the other station and the token.
#[must_use]
pub fn session_id(remote: Callsign, token: u64) -> String {
    format!("{}-{token:016x}", remote.as_str())
}

/// Something the host should know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// The session state changed.
    State(LinkState),
    /// A session started.
    Connected {
        /// The other station.
        remote: Callsign,
        /// Whether this station called.
        caller: bool,
    },
    /// The session just started goes on from a broken one.
    Resumed {
        /// The other station.
        remote: Callsign,
        /// The session's ID.
        session: String,
        /// Bytes of this station's data the other one already has.
        sent: u64,
        /// Bytes of the other station's data that arrived before.
        received: u64,
    },
    /// A session ended normally.
    Disconnected {
        /// The other station.
        remote: Callsign,
    },
    /// A session ended early.
    Failed {
        /// The other station.
        remote: Callsign,
        /// Why.
        reason: FailReason,
        /// The request that started it, when this station called.
        tag: Option<Tag>,
    },
    /// A session or broadcast was dropped on request.
    Aborted {
        /// The request that started it, if any.
        tag: Option<Tag>,
    },
    /// The next bytes of the other station's data arrived in a session.
    Received {
        /// The sending station.
        from: Callsign,
        /// The data.
        data: Vec<u8>,
    },
    /// The other station confirmed all the data of one request.
    Delivered {
        /// The receiving station.
        to: Callsign,
        /// Bytes of the request.
        bytes: usize,
        /// The request that sent it.
        tag: Option<Tag>,
    },
    /// The other station confirmed more of this station's data in the
    /// session.
    Acknowledged {
        /// The receiving station.
        to: Callsign,
        /// Bytes confirmed since the session started.
        total: u64,
        /// Bytes handed to the session and not yet confirmed.
        unconfirmed: usize,
    },
    /// The channel changed hands in a session.
    Turn {
        /// Whether this station now sends.
        sending: bool,
    },
    /// A datagram for this station or for everyone arrived.
    Datagram {
        /// The sending station.
        from: Callsign,
        /// Who it was for.
        to: Addressee,
        /// Which program or message type it is for.
        port: u8,
        /// The message.
        data: Vec<u8>,
    },
    /// A broadcast file arrived.
    File(ReceivedFile),
    /// A broadcast or datagram has gone out in full.
    Sent {
        /// The request that sent it.
        tag: Option<Tag>,
    },
    /// The sender's data mode changed.
    Mode(u8),
    /// The other station identified during a session.
    Identified(Callsign),
}

/// Why a request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The request needs the station to be idle.
    Busy,
    /// The request needs a session.
    NotConnected,
    /// The data is too long.
    TooLong,
    /// The file name is not valid.
    BadName,
    /// A setting is out of range.
    BadConfig,
    /// The broadcast or datagram cannot go out in overs as short as
    /// [`EngineConfig::max_over_ms`].
    OverLimit,
    /// A signature was asked for and there is no signing key.
    NoKey,
    /// This station does not keep sessions, so it cannot resume them.
    NoResume,
    /// No broken session has this ID.
    NoSuchSession,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => "busy",
            Self::NotConnected => "not connected",
            Self::TooLong => "too long",
            Self::BadName => "bad file name",
            Self::BadConfig => "bad setting",
            Self::OverLimit => "does not fit the transmit time limit",
            Self::NoKey => "no signing key",
            Self::NoResume => "this station does not keep sessions",
            Self::NoSuchSession => "no such saved session",
        })
    }
}

impl std::error::Error for EngineError {}

/// Engine settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineConfig {
    /// Link-layer settings, including the callsign.
    pub station: StationConfig,
    /// Whether to answer connect requests.
    pub listen: bool,
    /// Frame format of broadcasts and datagrams.
    pub format: BroadcastFormat,
    /// Repair packets of broadcasts, in percent of the source packets.
    pub repair_percent: u32,
    /// Times each datagram frame is sent, at least one.
    pub datagram_copies: usize,
    /// Longest over of a broadcast or datagram, in milliseconds of audio.
    /// Broadcasts take more overs and datagrams fewer copies to keep to
    /// it. Session overs have a shorter limit of their own.
    pub max_over_ms: u64,
    /// Profile of broadcasts and datagrams that do not ask for another.
    /// Sessions choose their own.
    pub broadcast_profile: ProfileId,
}

/// How to send one broadcast file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileOptions {
    /// Compress when that makes it smaller.
    pub compress: bool,
    /// Sign or not; left open, the file is signed when there is a key.
    pub sign: Option<bool>,
    /// Profile, if not [`EngineConfig::broadcast_profile`].
    pub profile: Option<ProfileId>,
}

impl Default for FileOptions {
    fn default() -> Self {
        Self {
            compress: true,
            sign: None,
            profile: None,
        }
    }
}

impl EngineConfig {
    /// Default settings for `call`.
    #[must_use]
    pub fn new(call: Callsign) -> Self {
        Self {
            station: StationConfig::new(call),
            listen: true,
            format: BroadcastFormat::Robust,
            repair_percent: 50,
            datagram_copies: 2,
            max_over_ms: DEFAULT_MAX_OVER_MS,
            broadcast_profile: ProfileId::Wide2300,
        }
    }
}

/// What an over carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverContent {
    /// Part of a session.
    Session(fathommodem_link::OverKind),
    /// Part of a broadcast or datagram.
    Broadcast,
}

/// One over: frames to send back to back.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    /// What it carries.
    pub content: OverContent,
    /// The frames, in order.
    pub frames: Vec<TxFrame>,
    /// Whether it identifies the station.
    pub identifies: bool,
}

impl Over {
    /// Air time in milliseconds, rounded up.
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        let samples: usize = self.frames.iter().map(|f| tx::frame_len(&f.header)).sum();
        (samples as u64 * 1000).div_ceil(u64::from(AUDIO_RATE))
    }
}

/// How to open a session.
#[derive(Clone, Copy)]
enum Opening {
    /// On-air version 3.
    Plain,
    /// A new one that can be resumed, with its token.
    Resumable(u64),
    /// The broken one with this token.
    Resume(u64),
}

enum Job {
    Session {
        /// Transfer ID number, given when the session was asked for.
        id: u64,
        remote: Callsign,
        data: Vec<u8>,
        tag: Option<Tag>,
        /// End the session once everything has gone through.
        close: bool,
        opening: Opening,
    },
    Broadcast {
        out: Box<OutgoingBroadcast>,
        profile: Profile,
        tag: Option<Tag>,
    },
    Datagram {
        frames: Vec<TxFrame>,
        tag: Option<Tag>,
    },
}

/// A broadcast or datagram going out.
enum Sending {
    Broadcast(Box<OutgoingBroadcast>, Profile),
    Datagram(Vec<TxFrame>),
}

/// Transfer reports kept for a host that is not taking them. Older
/// ones are dropped first.
pub const MAX_PENDING_TRANSFERS: usize = 1024;

/// A session, as its two transfers see it.
struct SessionTrack {
    id: u64,
    remote: Callsign,
    /// Bytes of the other station's data received.
    received: u64,
    /// Link counters when the session started.
    repeats_base: u64,
    failed_base: u64,
    /// SNR of the last session frame heard, in tenths of a dB.
    snr: Option<i32>,
    mode: Option<u8>,
}

/// One station: sessions, broadcasts and datagrams.
pub struct Engine {
    config: EngineConfig,
    /// Signs broadcasts. It never leaves the engine.
    signing_key: Option<SigningKey>,
    station: Station,
    state: LinkState,
    jobs: VecDeque<Job>,
    sending: Option<(Sending, Option<Tag>)>,
    /// Requests in the session under way: where each ends in the
    /// session's stream, its length and its tag.
    session_tags: VecDeque<(u64, usize, Option<Tag>)>,
    /// Bytes handed to the session so far.
    stream_end: u64,
    /// Bytes the other station has confirmed so far.
    confirmed: u64,
    codes: FrameCodes,
    broadcast_rx: BroadcastReceiver,
    /// Datagrams passed on lately, and when.
    recent_datagrams: VecDeque<(u64, Datagram)>,
    events: Vec<HostEvent>,
    /// Transfer reports not yet taken, oldest first.
    transfers: VecDeque<Transfer>,
    /// The session under way, as transfers see it.
    session: Option<SessionTrack>,
    /// Sessions started so far, for their transfer IDs.
    sessions: u64,
    /// SNR of the last broadcast frame heard, in tenths of a dB.
    broadcast_snr: Option<i32>,
    /// Engine clock at the last poll or receive.
    now: u64,
    /// Whether a client wants connect requests answered.
    wanted: bool,
    /// Datagrams heard that were meant for another station, each
    /// counted once however many copies arrived.
    pub datagrams_for_others: u64,
    /// Broadcast files that finished but could not be read.
    pub unreadable: u64,
}

impl Engine {
    /// A station that is idle.
    ///
    /// # Errors
    ///
    /// [`EngineError::BadConfig`] if a link setting is out of range.
    pub fn new(config: EngineConfig) -> Result<Self, EngineError> {
        let station = Station::new(config.station).map_err(|_| EngineError::BadConfig)?;
        Ok(Self {
            config,
            signing_key: None,
            station,
            state: LinkState::Idle,
            jobs: VecDeque::new(),
            sending: None,
            session_tags: VecDeque::new(),
            stream_end: 0,
            confirmed: 0,
            wanted: false,
            codes: FrameCodes::new(),
            broadcast_rx: BroadcastReceiver::new(),
            recent_datagrams: VecDeque::new(),
            events: Vec::new(),
            transfers: VecDeque::new(),
            session: None,
            sessions: 0,
            broadcast_snr: None,
            now: 0,
            datagrams_for_others: 0,
            unreadable: 0,
        })
    }

    /// This station's callsign.
    #[must_use]
    pub fn call(&self) -> Callsign {
        self.config.station.call
    }

    /// Number the next session this station opens. See
    /// [`Station::start_sessions_at`].
    pub fn start_sessions_at(&mut self, number: u8) {
        self.station.start_sessions_at(number);
    }

    /// Sign broadcasts with `key` unless a request asks otherwise, or with
    /// `None` send them unsigned.
    pub fn set_signing_key(&mut self, key: Option<SigningKey>) {
        self.signing_key = key;
    }

    /// The public half of the signing key, if there is one.
    #[must_use]
    pub fn public_key(&self) -> Option<[u8; 32]> {
        self.signing_key.as_ref().map(SigningKey::public_key)
    }

    /// The settings.
    #[must_use]
    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// The profile sessions start on.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        self.station.profile()
    }

    /// Where the session stands.
    #[must_use]
    pub fn state(&self) -> LinkState {
        self.state
    }

    /// Whether connect requests are answered.
    #[must_use]
    pub fn listening(&self) -> bool {
        self.config.listen || self.wanted
    }

    /// Requests waiting their turn, not counting the one under way.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.jobs.len()
    }

    /// Whether nothing is under way or waiting.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.station.is_idle()
            && self.state == LinkState::Idle
            && self.sending.is_none()
            && self.jobs.is_empty()
    }

    /// Link-layer counters.
    #[must_use]
    pub fn link_stats(&self) -> &LinkStats {
        self.station.stats()
    }

    /// Broadcast reception counters.
    #[must_use]
    pub fn broadcast_stats(&self) -> BroadcastRxStats {
        self.broadcast_rx.stats()
    }

    /// Take the events since the last call.
    pub fn take_events(&mut self) -> Vec<HostEvent> {
        std::mem::take(&mut self.events)
    }

    /// Transfer reports since the last call, oldest first. See
    /// [`crate::transfer`]. At most [`MAX_PENDING_TRANSFERS`] are kept.
    pub fn take_transfers(&mut self) -> Vec<Transfer> {
        self.transfers.drain(..).collect()
    }

    fn report(&mut self, transfer: Transfer) {
        if self.transfers.len() == MAX_PENDING_TRANSFERS {
            self.transfers.pop_front();
        }
        self.transfers.push_back(transfer);
    }

    fn broadcast_report(
        &mut self,
        file_id: u32,
        direction: Direction,
        peer: Peer,
        state: TransferState,
        bytes: u64,
        total: Option<u64>,
    ) {
        let snr = match direction {
            Direction::Send => None,
            Direction::Receive => self.broadcast_snr,
        };
        let failed = match direction {
            Direction::Send => 0,
            Direction::Receive => self.broadcast_rx.stats().failed,
        };
        self.report(Transfer {
            id: broadcast_id(file_id),
            kind: TransferKind::Broadcast,
            direction,
            station: self.call(),
            peer,
            state,
            bytes,
            total,
            retries: 0,
            snr_tenth_db: snr,
            mode: None,
            failed,
            at_ms: self.now,
            utc_ms: None,
        });
    }

    /// Start tracking a session with `remote`, unless one is tracked. A
    /// session this station asked for keeps the ID it was queued under;
    /// one another station opened gets the next.
    fn track_session(&mut self, remote: Callsign, id: Option<u64>) {
        if self.session.as_ref().is_some_and(|t| t.remote == remote) {
            return;
        }
        let id = id.unwrap_or_else(|| {
            self.sessions += 1;
            self.sessions
        });
        let stats = self.station.stats();
        self.session = Some(SessionTrack {
            id,
            remote,
            received: 0,
            repeats_base: stats.burst_repeats,
            failed_base: stats.failed,
            snr: None,
            mode: None,
        });
    }

    fn session_report(&mut self, direction: Direction, state: TransferState) {
        let Some(track) = &self.session else {
            return;
        };
        let stats = self.station.stats();
        let (suffix, bytes, total, retries) = match direction {
            Direction::Send => (
                "tx",
                self.confirmed,
                Some(self.stream_end),
                stats.burst_repeats.saturating_sub(track.repeats_base),
            ),
            Direction::Receive => ("rx", track.received, None, 0),
        };
        let transfer = Transfer {
            id: format!("s{}-{suffix}", track.id),
            kind: TransferKind::Session,
            direction,
            station: self.call(),
            peer: Peer::Station(Addressee::Station(track.remote)),
            state,
            bytes,
            total,
            retries,
            snr_tenth_db: track.snr,
            mode: track.mode,
            failed: stats.failed.saturating_sub(track.failed_base),
            at_ms: self.now,
            utc_ms: None,
        };
        self.report(transfer);
    }

    /// Report how the session's transfers ended, and stop tracking it.
    fn end_session_transfers(&mut self, clean: bool) {
        let Some(track) = &self.session else {
            return;
        };
        let received = track.received;
        if self.stream_end > 0 {
            let state = if clean && self.confirmed >= self.stream_end {
                TransferState::Delivered
            } else {
                TransferState::Interrupted
            };
            self.session_report(Direction::Send, state);
        }
        if received > 0 {
            let state = if clean {
                TransferState::Received
            } else {
                TransferState::Interrupted
            };
            self.session_report(Direction::Receive, state);
        }
        self.session = None;
    }

    /// Change the callsign.
    ///
    /// # Errors
    ///
    /// [`EngineError::Busy`] unless the station is idle.
    pub fn set_call(&mut self, call: Callsign) -> Result<(), EngineError> {
        if call == self.config.station.call {
            return Ok(());
        }
        if !self.is_idle() {
            return Err(EngineError::Busy);
        }
        let mut config = self.config;
        config.station.call = call;
        let mut station = Station::new(config.station).map_err(|_| EngineError::BadConfig)?;
        station.start_sessions_at(self.station.next_session());
        self.station = station;
        self.config = config;
        Ok(())
    }

    /// Answer connect requests or not.
    pub fn set_listen(&mut self, listen: bool) {
        self.config.listen = listen;
    }

    /// Whether a client wants connect requests answered while it is there,
    /// whatever the station's own setting is.
    pub fn set_wanted(&mut self, wanted: bool) {
        self.wanted = wanted;
    }

    /// Send `data` to `remote` in a session. If a session with `remote`
    /// is up or being set up, and no other request waits, the data joins
    /// it. Otherwise, after any earlier requests, the engine calls
    /// `remote`, sends the data, and ends the session once everything
    /// queued at both ends has gone through.
    ///
    /// # Errors
    ///
    /// [`EngineError::TooLong`] if `data` is over [`MAX_SESSION`].
    pub fn send(
        &mut self,
        remote: Callsign,
        data: Vec<u8>,
        tag: Option<Tag>,
    ) -> Result<(), EngineError> {
        if data.len() > MAX_SESSION {
            return Err(EngineError::TooLong);
        }
        let open = self.jobs.is_empty()
            && self.station.remote() == Some(remote)
            && matches!(self.state, LinkState::Connecting | LinkState::Connected);
        if open {
            return self.write_tagged(&data, tag);
        }
        self.queue_session(remote, data, tag, true, Opening::Plain);
        Ok(())
    }

    /// Open a session with `remote`, after any earlier requests, that
    /// stays up until [`Engine::disconnect`]. `data` goes out first.
    ///
    /// # Errors
    ///
    /// [`EngineError::TooLong`] if `data` is over [`MAX_SESSION`].
    pub fn connect(
        &mut self,
        remote: Callsign,
        data: Vec<u8>,
        tag: Option<Tag>,
    ) -> Result<(), EngineError> {
        if data.len() > MAX_SESSION {
            return Err(EngineError::TooLong);
        }
        self.queue_session(remote, data, tag, false, Opening::Plain);
        Ok(())
    }

    /// Open a session like [`Engine::connect`] that can be resumed if it
    /// breaks. `token` is a random number other than 0. Returns the
    /// session's ID.
    ///
    /// # Errors
    ///
    /// [`EngineError::TooLong`] if `data` is over [`MAX_SESSION`], and
    /// [`EngineError::NoResume`] unless [`StationConfig::resumable`] is set.
    pub fn connect_resumable(
        &mut self,
        remote: Callsign,
        data: Vec<u8>,
        token: u64,
        tag: Option<Tag>,
    ) -> Result<String, EngineError> {
        if !self.config.station.resumable {
            return Err(EngineError::NoResume);
        }
        if data.len() > MAX_SESSION {
            return Err(EngineError::TooLong);
        }
        if token == 0 {
            return Err(EngineError::BadConfig);
        }
        self.queue_session(remote, data, tag, false, Opening::Resumable(token));
        Ok(session_id(remote, token))
    }

    /// Call the other station of the broken session `id`, after any earlier
    /// requests, and go on with it. It stays up until
    /// [`Engine::disconnect`]. The request is delivered once everything that
    /// was waiting has gone through.
    ///
    /// # Errors
    ///
    /// [`EngineError::NoSuchSession`] if no such session is kept.
    pub fn resume_session(&mut self, id: &str, tag: Option<Tag>) -> Result<(), EngineError> {
        let (remote, token) = self.find_session(id)?;
        self.queue_session(remote, Vec::new(), tag, false, Opening::Resume(token));
        Ok(())
    }

    /// Forget the broken session `id`.
    ///
    /// # Errors
    ///
    /// [`EngineError::NoSuchSession`] if no such session is kept.
    pub fn discard_session(&mut self, id: &str) -> Result<(), EngineError> {
        let (remote, token) = self.find_session(id)?;
        self.station.forget(remote, token);
        Ok(())
    }

    fn find_session(&self, id: &str) -> Result<(Callsign, u64), EngineError> {
        self.saved_sessions()
            .iter()
            .map(|c| (c.remote, c.token))
            .find(|&(remote, token)| session_id(remote, token) == id)
            .ok_or(EngineError::NoSuchSession)
    }

    /// The broken sessions this station can resume, oldest first. The one
    /// under way is not among them.
    #[must_use]
    pub fn saved_sessions(&self) -> &[SessionCheckpoint] {
        self.station.checkpoints()
    }

    /// Keep a broken session from before a restart.
    pub fn keep_session(&mut self, session: SessionCheckpoint) {
        self.station.keep(session);
    }

    /// Every broken session and the one under way, to save them.
    #[must_use]
    pub fn session_checkpoints(&self) -> Vec<SessionCheckpoint> {
        let mut all = self.station.checkpoints().to_vec();
        all.extend(self.station.checkpoint());
        all
    }

    /// While these stay the same, the last
    /// [`Engine::session_checkpoints`] saved are good enough.
    #[must_use]
    pub fn session_marks(&self) -> Vec<SessionMark> {
        self.station.marks()
    }

    /// Queue a session job and report it `queued` under the ID it keeps.
    fn queue_session(
        &mut self,
        remote: Callsign,
        data: Vec<u8>,
        tag: Option<Tag>,
        close: bool,
        opening: Opening,
    ) {
        self.sessions += 1;
        let id = self.sessions;
        let total = data.len() as u64;
        self.jobs.push_back(Job::Session {
            id,
            remote,
            data,
            tag,
            close,
            opening,
        });
        self.waiting_session_report(id, remote, TransferState::Queued, total);
        self.start_job();
    }

    /// Report a session that has not started: nothing sent, no link
    /// figures yet.
    fn waiting_session_report(
        &mut self,
        id: u64,
        remote: Callsign,
        state: TransferState,
        total: u64,
    ) {
        self.report(Transfer {
            id: format!("s{id}-tx"),
            kind: TransferKind::Session,
            direction: Direction::Send,
            station: self.call(),
            peer: Peer::Station(Addressee::Station(remote)),
            state,
            bytes: 0,
            total: Some(total),
            retries: 0,
            snr_tenth_db: None,
            mode: None,
            failed: 0,
            at_ms: self.now,
            utc_ms: None,
        });
    }

    /// Add `data` to the session that is up or being set up, whichever
    /// station called.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotConnected`] without a session, and
    /// [`EngineError::TooLong`] if too much would wait unconfirmed.
    pub fn write(&mut self, data: &[u8], tag: Option<Tag>) -> Result<(), EngineError> {
        if !matches!(self.state, LinkState::Connecting | LinkState::Connected) {
            return Err(EngineError::NotConnected);
        }
        self.write_tagged(data, tag)
    }

    fn write_tagged(&mut self, data: &[u8], tag: Option<Tag>) -> Result<(), EngineError> {
        self.station.send(data).map_err(|e| match e {
            LinkError::TooLong => EngineError::TooLong,
            _ => EngineError::NotConnected,
        })?;
        self.stream_end += data.len() as u64;
        if tag.is_some() || data.is_empty() {
            self.session_tags
                .push_back((self.stream_end, data.len(), tag));
        }
        Ok(())
    }

    /// Bytes handed to the session and not yet confirmed, and bytes of
    /// session requests still waiting their turn.
    #[must_use]
    pub fn unconfirmed(&self) -> usize {
        let waiting: usize = self
            .jobs
            .iter()
            .map(|j| match j {
                Job::Session { data, .. } => data.len(),
                Job::Broadcast { .. } | Job::Datagram { .. } => 0,
            })
            .sum();
        self.station.queued() + waiting
    }

    /// The other station in the session, if one is up or being set up.
    #[must_use]
    pub fn remote(&self) -> Option<Callsign> {
        self.station.remote()
    }

    /// End the session once everything queued at both ends has gone
    /// through. Does nothing without a session.
    pub fn disconnect(&mut self) {
        for job in &mut self.jobs {
            if let Job::Session { close, .. } = job {
                *close = true;
            }
        }
        if matches!(self.state, LinkState::Connecting | LinkState::Connected) {
            self.station.disconnect();
            self.set_state(LinkState::Disconnecting);
        }
    }

    /// [`EngineConfig::max_over_ms`] in samples.
    fn max_over_samples(&self) -> usize {
        let samples = self.config.max_over_ms.saturating_mul(AUDIO_RATE.into()) / 1000;
        usize::try_from(samples).unwrap_or(usize::MAX)
    }

    fn profile_or_default(&self, profile: Option<ProfileId>) -> Profile {
        profile.unwrap_or(self.config.broadcast_profile).profile()
    }

    fn queue_broadcast(
        &mut self,
        contents: &[u8],
        name: &str,
        options: FileOptions,
        tag: Option<Tag>,
    ) -> Result<(), EngineError> {
        let profile = self.profile_or_default(options.profile);
        let signing_key = match options.sign {
            Some(false) => None,
            Some(true) => Some(self.signing_key.as_ref().ok_or(EngineError::NoKey)?),
            None => self.signing_key.as_ref(),
        };
        let call = self.call();
        let request = BroadcastRequest {
            contents,
            name,
            station: call.as_str(),
            type_hint: "",
            compress: options.compress,
            signing_key,
            format: self.config.format,
            repair_percent: self.config.repair_percent,
        };
        let out = OutgoingBroadcast::new(&request).map_err(|e| match e {
            BroadcastError::Data(fathommodem_broadcast::DataError::BadName) => EngineError::BadName,
            _ => EngineError::TooLong,
        })?;
        if !out.fits(&profile, self.max_over_samples()) {
            return Err(EngineError::OverLimit);
        }
        let size = contents.len() as u64;
        self.broadcast_report(
            out.file_id(),
            Direction::Send,
            Peer::Station(Addressee::All),
            TransferState::Queued,
            0,
            Some(size),
        );
        self.jobs.push_back(Job::Broadcast {
            out: Box::new(out),
            profile,
            tag,
        });
        Ok(())
    }

    /// Send a datagram to `port`, after any earlier requests, on `profile`
    /// or on [`EngineConfig::broadcast_profile`].
    ///
    /// # Errors
    ///
    /// [`EngineError::TooLong`] if `data` is over [`MAX_DATAGRAM`], and
    /// [`EngineError::OverLimit`] if one copy takes too long to send.
    pub fn datagram(
        &mut self,
        to: Addressee,
        port: u8,
        data: &[u8],
        profile: Option<ProfileId>,
        tag: Option<Tag>,
    ) -> Result<(), EngineError> {
        if data.len() > MAX_DATAGRAM {
            return Err(EngineError::TooLong);
        }
        let datagram = Datagram {
            from: self.call(),
            to: match to {
                Addressee::All => None,
                Addressee::Station(call) => Some(call),
            },
            port,
            data: data.to_vec(),
        };
        let profile = self.profile_or_default(profile);
        let frames = datagram_over(
            &datagram,
            self.config.format,
            self.config.datagram_copies,
            &profile,
            self.max_over_samples(),
            &mut self.codes,
        )
        .map_err(|e| match e {
            BroadcastError::OverLimit => EngineError::OverLimit,
            _ => EngineError::TooLong,
        })?;
        self.jobs.push_back(Job::Datagram { frames, tag });
        Ok(())
    }

    /// Broadcast a file, after any earlier requests.
    ///
    /// # Errors
    ///
    /// [`EngineError::BadName`] if the name is not valid,
    /// [`EngineError::TooLong`] if the file is too large, and
    /// [`EngineError::OverLimit`] if one packet takes too long to send. Also
    /// [`EngineError::NoKey`] if a signature is asked for without a key.
    pub fn broadcast_file(
        &mut self,
        name: &str,
        contents: &[u8],
        options: FileOptions,
        tag: Option<Tag>,
    ) -> Result<(), EngineError> {
        self.queue_broadcast(contents, name, options, tag)
    }

    /// Drop the session or broadcast under way at once, without telling
    /// the other station. Requests still waiting are kept. If the last over
    /// did not end with the callsign, one more over follows that only
    /// identifies.
    pub fn abort(&mut self) {
        let in_session = self.state != LinkState::Idle || !self.station.is_idle();
        if in_session {
            // The next session must not look like the one dropped, and one
            // that can be resumed stays kept.
            if let Ok(mut station) = Station::new(self.config.station) {
                for session in self.session_checkpoints() {
                    station.keep(session);
                }
                station.start_sessions_at(self.station.next_session());
                if let Some(end) = self.station.unidentified() {
                    station.identify_for(end);
                }
                self.station = station;
            }
            self.end_session_transfers(false);
            self.end_session(|tag| HostEvent::Aborted { tag });
            self.set_state(LinkState::Idle);
        }
        if let Some((sending, tag)) = self.sending.take() {
            if let Sending::Broadcast(out, _) = &sending {
                self.broadcast_report(
                    out.file_id(),
                    Direction::Send,
                    Peer::Station(Addressee::All),
                    TransferState::Interrupted,
                    out.bytes_sent(),
                    Some(out.size()),
                );
                if out.bytes_sent() > 0 {
                    self.station.identify_for(self.now);
                }
            }
            self.events.push(HostEvent::Aborted { tag });
        }
    }

    fn set_state(&mut self, state: LinkState) {
        if self.state != state {
            self.state = state;
            self.events.push(HostEvent::State(state));
        }
    }

    /// When the engine next wants [`Engine::poll`], in milliseconds.
    #[must_use]
    pub fn wake_ms(&self) -> Option<u64> {
        let ours = (self.station.is_idle()
            && self.state == LinkState::Idle
            && (self.sending.is_some() || !self.jobs.is_empty()))
        .then_some(0);
        match (self.station.wake_ms(), ours) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn start_job(&mut self) {
        if !self.station.is_idle() || self.state != LinkState::Idle || self.sending.is_some() {
            return;
        }
        match self.jobs.pop_front() {
            None => {}
            Some(Job::Session {
                id,
                remote,
                data,
                tag,
                close,
                opening,
            }) => {
                let opened = match opening {
                    Opening::Plain => self.station.connect(remote),
                    Opening::Resumable(token) => self.station.connect_resumable(remote, token),
                    Opening::Resume(token) => self.station.resume(remote, token),
                };
                if opened.is_err() {
                    let total = data.len() as u64;
                    self.waiting_session_report(id, remote, TransferState::Interrupted, total);
                    self.events.push(HostEvent::Aborted { tag });
                    return;
                }
                self.stream_end = 0;
                self.confirmed = 0;
                self.session_tags.clear();
                self.session = None;
                self.track_session(remote, Some(id));
                self.set_state(LinkState::Connecting);
                if let Some(kept) = self.station.checkpoint() {
                    // Going on: the request is what was still waiting.
                    self.confirmed = kept.sent();
                    self.stream_end = self.confirmed + kept.waiting() as u64;
                    self.session_tags
                        .push_back((self.stream_end, kept.waiting(), tag));
                } else if self.write_tagged(&data, tag).is_err() {
                    self.abort();
                    return;
                }
                if close {
                    self.station.disconnect();
                    self.set_state(LinkState::Disconnecting);
                }
            }
            Some(Job::Broadcast { out, profile, tag }) => {
                self.sending = Some((Sending::Broadcast(out, profile), tag));
            }
            Some(Job::Datagram { frames, tag }) => {
                self.sending = Some((Sending::Datagram(frames), tag));
            }
        }
    }

    /// The over to send now, if any. Call whenever the channel is clear.
    pub fn poll(&mut self, now: u64) -> Option<Over> {
        self.now = self.now.max(now);
        self.start_job();
        let over = self.station.poll(now);
        self.collect();
        if let Some(t) = over {
            return Some(Over {
                content: OverContent::Session(t.kind),
                frames: t.frames,
                identifies: t.identifies,
            });
        }
        if !self.station.is_idle() || self.state != LinkState::Idle {
            return None;
        }
        let max_over = self.max_over_samples();
        let (sending, tag) = self.sending.as_mut()?;
        let tag = *tag;
        let (frames, done, progress) = match sending {
            Sending::Broadcast(out, profile) => {
                let frames = out.next_over(profile, max_over, &mut self.codes);
                let progress = (out.file_id(), out.bytes_sent(), out.size());
                (frames, out.is_done(), Some(progress))
            }
            Sending::Datagram(frames) => (std::mem::take(frames), true, None),
        };
        if let Some((file_id, bytes, size)) = progress {
            let state = if done {
                TransferState::Sent
            } else {
                TransferState::Transmitting
            };
            self.broadcast_report(
                file_id,
                Direction::Send,
                Peer::Station(Addressee::All),
                state,
                bytes,
                Some(size),
            );
        }
        if done {
            self.sending = None;
            self.events.push(HostEvent::Sent { tag });
        }
        Some(Over {
            content: OverContent::Broadcast,
            frames,
            identifies: true,
        })
    }

    /// Take the frames heard in one over, which ended at `now`.
    pub fn receive(&mut self, frames: &[RxFrame], now: u64, decoder: &mut dyn CodewordDecoder) {
        self.now = self.now.max(now);
        let mut done = Vec::new();
        let mut rest = Vec::new();
        let tenths = |frame: &RxFrame| (frame.snr_db * 10.0).round() as i32;
        for frame in frames {
            if let Some(datagram) = self.broadcast_rx.datagram(frame, decoder) {
                if let Some(datagram) = datagram {
                    self.datagram_received(datagram, now);
                }
            } else if self.broadcast_rx.push(frame, decoder, &mut done) {
                self.broadcast_snr = Some(tenths(frame));
            } else {
                rest.push(frame.clone());
            }
        }
        if let (Some(track), Some(last)) = (self.session.as_mut(), rest.last()) {
            track.snr = Some(tenths(last));
        }
        let open = self.listening() || !self.station.is_idle() || self.state != LinkState::Idle;
        if !rest.is_empty() && open {
            self.station.receive(&rest, now, decoder);
        }
        self.completed(done);
        self.collect();
    }

    fn completed(&mut self, done: Vec<Completed>) {
        for completed in done {
            match completed.result {
                Ok(file) => {
                    let size = file.contents.len() as u64;
                    self.broadcast_report(
                        completed.file_id,
                        Direction::Receive,
                        Peer::Named(file.station.clone()),
                        TransferState::Verified,
                        size,
                        Some(size),
                    );
                    self.file_received(file);
                }
                Err(_) => {
                    self.unreadable += 1;
                    self.broadcast_report(
                        completed.file_id,
                        Direction::Receive,
                        Peer::Unknown,
                        TransferState::Rejected,
                        0,
                        None,
                    );
                }
            }
        }
    }

    /// Save what this station has heard of broadcasts it has not finished
    /// receiving, so a restarted station can carry on with them. Store it
    /// before stopping and hand it to [`resume_broadcasts`](Self::resume_broadcasts)
    /// after starting again. Sessions are not included.
    #[must_use]
    pub fn broadcast_checkpoint(&self) -> Vec<u8> {
        self.broadcast_rx.checkpoint()
    }

    /// Carry on with the broadcasts in a [`broadcast_checkpoint`](Self::broadcast_checkpoint).
    /// Files it finishes are reported as [`HostEvent::File`], only after
    /// their file ID and checksum match. Resuming the same checkpoint
    /// twice is harmless, and a damaged one changes nothing.
    ///
    /// # Errors
    ///
    /// If the checkpoint is not one, is damaged, or holds a bad packet.
    pub fn resume_broadcasts(&mut self, checkpoint: &[u8]) -> Result<(), CheckpointError> {
        let mut done = Vec::new();
        self.broadcast_rx.resume(checkpoint, &mut done)?;
        self.completed(done);
        Ok(())
    }

    fn file_received(&mut self, file: ReceivedFile) {
        self.events.push(HostEvent::File(file));
    }

    fn datagram_received(&mut self, datagram: Datagram, now: u64) {
        while self
            .recent_datagrams
            .front()
            .is_some_and(|(at, _)| now.saturating_sub(*at) > DATAGRAM_MEMORY_MS)
        {
            self.recent_datagrams.pop_front();
        }
        if self.recent_datagrams.iter().any(|(_, d)| *d == datagram) {
            return;
        }
        self.recent_datagrams.push_back((now, datagram.clone()));
        let to = match datagram.to {
            None => Addressee::All,
            Some(call) if call == self.call() => Addressee::Station(call),
            Some(_) => {
                self.datagrams_for_others += 1;
                return;
            }
        };
        self.events.push(HostEvent::Datagram {
            from: datagram.from,
            to,
            port: datagram.port,
            data: datagram.data,
        });
    }

    /// Close out every request still in the session with `event`; one
    /// event with no tag if none is waiting.
    fn end_session(&mut self, event: impl Fn(Option<Tag>) -> HostEvent) {
        let waiting: Vec<Option<Tag>> =
            self.session_tags.drain(..).map(|(_, _, tag)| tag).collect();
        if waiting.is_empty() {
            self.events.push(event(None));
        }
        for tag in waiting {
            self.events.push(event(tag));
        }
        self.stream_end = 0;
        self.confirmed = 0;
    }

    /// The other station has the first `bytes` of the session's stream.
    fn confirm(&mut self, remote: Callsign, bytes: u64) {
        self.confirmed = bytes;
        while let Some(&(end, len, tag)) = self.session_tags.front() {
            if end > bytes {
                break;
            }
            self.session_tags.pop_front();
            self.events.push(HostEvent::Delivered {
                to: remote,
                bytes: len,
                tag,
            });
        }
    }

    /// Turn link events into host events.
    fn collect(&mut self) {
        for event in self.station.take_events() {
            match event {
                Event::Connected { remote, caller } => {
                    if !caller {
                        self.stream_end = 0;
                        self.confirmed = 0;
                        self.session_tags.clear();
                    }
                    let state = if self.state == LinkState::Disconnecting {
                        LinkState::Disconnecting
                    } else {
                        LinkState::Connected
                    };
                    self.set_state(state);
                    self.events.push(HostEvent::Connected { remote, caller });
                    self.track_session(remote, None);
                    if self.stream_end > 0 {
                        self.session_report(Direction::Send, TransferState::Transmitting);
                    }
                    // Requests with nothing to send are done once the
                    // session is up.
                    while let Some(&(_, 0, tag)) = self.session_tags.front() {
                        self.session_tags.pop_front();
                        self.events.push(HostEvent::Delivered {
                            to: remote,
                            bytes: 0,
                            tag,
                        });
                    }
                }
                Event::Resumed {
                    remote,
                    sent,
                    received,
                } => {
                    if let Some(track) = self.session.as_mut() {
                        track.received = received;
                    }
                    self.stream_end = sent + self.station.queued() as u64;
                    let session = self
                        .station
                        .session_token()
                        .map_or(String::new(), |token| session_id(remote, token));
                    self.events.push(HostEvent::Resumed {
                        remote,
                        session,
                        sent,
                        received,
                    });
                    self.confirm(remote, sent);
                }
                Event::Received { remote, data } => {
                    self.track_session(remote, None);
                    if let Some(track) = self.session.as_mut() {
                        track.received += data.len() as u64;
                    }
                    self.session_report(Direction::Receive, TransferState::Receiving);
                    self.events.push(HostEvent::Received { from: remote, data });
                }
                Event::Delivered { remote, bytes } => {
                    self.confirm(remote, bytes);
                    self.events.push(HostEvent::Acknowledged {
                        to: remote,
                        total: bytes,
                        unconfirmed: self.station.queued(),
                    });
                    self.session_report(Direction::Send, TransferState::Transmitting);
                }
                Event::Turn { sending } => self.events.push(HostEvent::Turn { sending }),
                Event::ModeChanged { mode } => {
                    if let Some(track) = self.session.as_mut() {
                        track.mode = Some(mode);
                    }
                    self.events.push(HostEvent::Mode(mode));
                }
                Event::Identified { call } => self.events.push(HostEvent::Identified(call)),
                Event::Disconnected { remote } => {
                    self.end_session_transfers(true);
                    // Anything not confirmed by now did not go through.
                    let left: Vec<Option<Tag>> =
                        self.session_tags.drain(..).map(|(_, _, tag)| tag).collect();
                    for tag in left {
                        self.events.push(HostEvent::Aborted { tag });
                    }
                    self.stream_end = 0;
                    self.confirmed = 0;
                    self.events.push(HostEvent::Disconnected { remote });
                    self.set_state(LinkState::Idle);
                }
                Event::Failed { remote, reason } => {
                    self.end_session_transfers(false);
                    self.end_session(|tag| HostEvent::Failed {
                        remote,
                        reason,
                        tag,
                    });
                    self.set_state(LinkState::Idle);
                }
            }
        }
    }
}
