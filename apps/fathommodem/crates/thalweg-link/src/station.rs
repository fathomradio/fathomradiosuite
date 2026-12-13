// SPDX-License-Identifier: GPL-2.0-or-later

//! One station's link state machine.
//!
//! A [`Station`] is driven from outside with a clock in milliseconds:
//!
//! - [`Station::poll`] is called whenever the channel is clear. It
//!   returns the over the station wants to send now, if any.
//! - [`Station::receive`] hands it the frames the PHY found in an over
//!   from the other station, once that over has ended.
//! - [`Station::wake_ms`] says when the station next wants to be polled,
//!   for a timeout or a delayed reply.
//!
//! The station never keys a radio itself; whoever drives it decides
//! what to do with a [`Transmission`].
//!
//! # Session
//!
//! A session carries data both ways. Each station has one byte stream
//! to the other for the whole session: the host adds to it with
//! [`Station::send`] whenever it likes, and the other station's host
//! gets the bytes in order, as they arrive, in [`Event::Received`].
//! The channel is half-duplex, so one station holds it at a time and
//! sends data bursts, and the other acknowledges them.
//!
//! Control messages go out in the [`CONTROL`] format, on the robust
//! low-SNR profile. Once the session is up and the other station is
//! heard at [`FAST_CONTROL_MIN_SNR_DB`] or better, or at
//! [`FAST_CONTROL_CLEAN_SNR_DB`] or better after clean data bursts,
//! acknowledgements, turn, break and identification messages go out in
//! the shorter [`FAST_CONTROL`] format instead, each one twice in the
//! same frame (see [`CONTROL_COPIES`]). A control message that goes
//! unanswered puts the rest of the session back on [`CONTROL`].
//!
//! 1. The caller sends a connect request with both callsigns, in the
//!    control format, and repeats it until accepted or out of tries.
//! 2. The called station answers with a connect accept that names the
//!    first data mode, chosen from the SNR of the request. The caller
//!    holds the channel first.
//! 3. The station holding the channel sends data bursts; the other one
//!    acknowledges each one. A burst is up to eight frames in one mode;
//!    the acknowledgement says which codewords decoded, how much of the
//!    stream has arrived in one piece, the mode for the next burst, and
//!    whether the acknowledging station wants the channel.
//! 4. The holder hands the channel over with a turn message when the
//!    other station wants it and either everything the holder had has
//!    been confirmed, or the other station has data waiting and the
//!    holder has kept the channel for [`StationConfig::max_hold_ms`]. A
//!    turn message given part way says so, and the channel comes back
//!    once the other station is through or its own hold time is up. The turn message names the mode
//!    of the other station's first burst, chosen from the SNR of what
//!    the holder last heard from it. The other station answers with its
//!    first burst, which also confirms the turn.
//! 5. When the holder has nothing to send and the other station has not
//!    asked for the channel, the channel goes quiet. If the listening
//!    station then has something to send, it waits until the holder
//!    has clearly stopped and sends a break message, which the holder
//!    answers with a turn message. A called station that has not heard
//!    the caller since the handshake waits longer, so that if its
//!    connect accept was lost, the caller's repeated request comes
//!    first.
//! 6. The session ends once a host asks for it, its station holds the
//!    channel with everything confirmed, and the other station does not
//!    want the channel, so data queued at both ends goes through first.
//!    The holder then sends a disconnect, and the other station
//!    confirms it. A holder whose channel has been
//!    quiet for [`StationConfig::idle_timeout_ms`] ends the session the
//!    same way.
//!
//! Both callsigns are in every handshake message, so each station
//! identifies at the start and the end of the session. During a long
//! session each station adds an identification message to its next over
//! once [`StationConfig::id_interval_ms`] has passed since it last
//! identified.
//!
//! # Retransmission and soft combining
//!
//! The sender keeps each codeword that did not decode. If the next
//! burst uses the same code, those codewords lead the burst, bit for
//! bit the same and in the same order, and the receiver adds their soft
//! values to the ones it kept from before, so each repeat gains about
//! 3 dB. If the code changed, the missing bytes are cut into new
//! codewords of the new mode instead. Both ends keep this state for each
//! direction across turns.
//!
//! If the sender hears no acknowledgement, it sends the same burst
//! again, with the same burst number, and the receiver combines every
//! codeword it still lacks. If that goes unanswered as well, the sender
//! drops a mode and starts a new burst, skipping a burst number so the
//! receiver knows not to line up its kept codewords with it.
//!
//! A lost turn or break message is sent again after a wait long enough
//! for the longest answer. A station that gets a turn message again
//! after taking the channel knows its first burst was lost, and sends
//! it again at once.

use alloc::vec;
use alloc::vec::Vec;
use core::mem;

use thalweg_phy::{FrameType, Profile, RxFrame};

use crate::callsign::Callsign;
use crate::codec::{data_sequence, split_sequence, Codes, CodewordDecoder, OverKind, Transmission};
use crate::error::LinkError;
use crate::message::{Ack, Message};
use crate::mode::{
    snr_ceiling, BurstQuality, CodeId, Mode, RateControl, BURST_TARGET_MS, CONTROL, FAST_CONTROL,
    FAST_CONTROL_CLEAN_BURSTS, FAST_CONTROL_CLEAN_SNR_DB, FAST_CONTROL_MIN_SNR_DB, MODES, TOP_MODE,
};
use crate::ranges::RangeSet;

/// Most bytes a station keeps queued and not yet confirmed.
pub const MAX_TRANSFER_BYTES: usize = 1 << 24;

/// Most bytes one station sends in one session. Stream offsets are 32
/// bits.
pub const MAX_STREAM_BYTES: u64 = u32::MAX as u64;

/// Copies of each control message in a [`FAST_CONTROL`] frame. The
/// receiver adds their soft values before decoding. [`CONTROL`] frames
/// send each message once, with extra parity instead.
pub const CONTROL_COPIES: usize = 2;

/// Extra time a station waits for an answer beyond the answer's own
/// air time and two turnarounds, in milliseconds.
const ANSWER_SLACK_MS: u64 = 500;

/// Longer than any over, in milliseconds.
const LONGEST_OVER_MS: u64 = BURST_TARGET_MS + 4000;

/// An over that starts this close to the end of the identification
/// interval identifies, so that no over ends past it.
const ID_LOOKAHEAD_MS: u64 = LONGEST_OVER_MS;

/// Station settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StationConfig {
    /// This station's callsign.
    pub call: Callsign,
    /// Time from the end of a received over to the start of the reply,
    /// covering transmit/receive switching, in milliseconds.
    pub turnaround_ms: u64,
    /// Longest time between identifications during a session, in
    /// milliseconds; ten minutes by default. An over identifies if it
    /// could otherwise end past this interval.
    pub id_interval_ms: u64,
    /// Fastest mode this station will use or ask for.
    pub top_mode: u8,
    /// Connect, disconnect, turn and break messages sent before giving
    /// up.
    pub tries: u32,
    /// Bursts in a row without an acknowledgement before the sender
    /// gives up.
    pub max_misses: u32,
    /// Quiet time after which the station holding the channel ends the
    /// session, in milliseconds. A listening station that hears nothing
    /// for twice as long drops the session.
    pub idle_timeout_ms: u64,
    /// Longest time a station keeps the channel while the other station
    /// wants it, in milliseconds.
    pub max_hold_ms: u64,
}

impl StationConfig {
    /// Default settings for `call`.
    #[must_use]
    pub fn new(call: Callsign) -> Self {
        Self {
            call,
            turnaround_ms: 300,
            id_interval_ms: 10 * 60 * 1000,
            top_mode: TOP_MODE,
            tries: 6,
            max_misses: 12,
            idle_timeout_ms: 120_000,
            max_hold_ms: 60_000,
        }
    }
}

/// Why a session ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailReason {
    /// The called station never answered.
    NoAnswer,
    /// Too many bursts, turns or breaks went unanswered.
    LinkLost,
    /// Nothing was heard from the other station for too long.
    Idle,
}

/// Something that happened, for the host to show or act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A session started.
    Connected {
        /// The other station.
        remote: Callsign,
        /// Whether this station called.
        caller: bool,
    },
    /// The next bytes of the other station's stream arrived.
    Received {
        /// The sending station.
        remote: Callsign,
        /// The bytes, following on from the last ones passed on.
        data: Vec<u8>,
    },
    /// The other station confirmed more of this station's stream.
    Delivered {
        /// The receiving station.
        remote: Callsign,
        /// Bytes of the stream confirmed so far, in total.
        bytes: u64,
    },
    /// The channel changed hands.
    Turn {
        /// Whether this station now holds the channel and sends.
        sending: bool,
    },
    /// This station's data mode changed.
    ModeChanged {
        /// New mode index.
        mode: u8,
    },
    /// A station identified.
    Identified {
        /// The station.
        call: Callsign,
    },
    /// The session ended normally.
    Disconnected {
        /// The other station.
        remote: Callsign,
    },
    /// The session ended early.
    Failed {
        /// The other station.
        remote: Callsign,
        /// Why.
        reason: FailReason,
    },
}

/// Counters for one station.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkStats {
    /// Overs sent.
    pub overs: u64,
    /// Air time of those overs, in milliseconds.
    pub air_ms: u64,
    /// Air time of data bursts, in milliseconds.
    pub data_air_ms: u64,
    /// Data bursts sent, including repeats.
    pub bursts: u64,
    /// Bursts sent again because no acknowledgement came.
    pub burst_repeats: u64,
    /// Times the sender gave up waiting for an acknowledgement.
    pub ack_timeouts: u64,
    /// Data codewords sent.
    pub data_codewords: u64,
    /// Data codewords sent again bit for bit, for soft combining.
    pub combined_resends: u64,
    /// Codewords received and decoded.
    pub decoded: u64,
    /// Codewords received that did not decode.
    pub failed: u64,
    /// Codewords that decoded only after soft combining.
    pub combined_recoveries: u64,
    /// Turn messages sent, including repeats.
    pub turns: u64,
    /// Break messages sent, including repeats.
    pub breaks: u64,
    /// Data bursts sent in each mode.
    pub bursts_per_mode: [u64; MODES.len()],
    /// Probes asked for: bursts this station asked the other one to
    /// send one mode above the SNR ceiling.
    pub probes: u64,
}

/// A codeword of stream data, kept until it is acknowledged.
#[derive(Clone, Debug)]
struct Segment {
    start: u32,
    end: u32,
    info: Vec<u8>,
}

#[derive(Clone, Debug)]
struct SentBurst {
    id: u8,
    mode: u8,
    /// Stream data per codeword; `None` for identification and fill.
    slots: Vec<Option<Segment>>,
    over: Transmission,
    repeated: bool,
}

/// This station's stream to the other one.
#[derive(Clone, Debug)]
struct Outbound {
    /// Stream offset of `data[0]`; everything before it is confirmed.
    base: u32,
    /// The stream from `base` to the end of what the host has queued.
    data: Vec<u8>,
    confirmed: RangeSet,
    /// Confirmed bytes last reported to the host.
    reported: u32,
    mode: u8,
    /// Codewords of the last burst that did not decode, in order.
    resend: Vec<Segment>,
    resend_code: Option<CodeId>,
    next_burst: u8,
}

impl Outbound {
    fn new(data: Vec<u8>) -> Self {
        Self {
            base: 0,
            data,
            confirmed: RangeSet::new(),
            reported: 0,
            mode: 0,
            resend: Vec::new(),
            resend_code: None,
            next_burst: 0,
        }
    }

    /// Stream offset of the end of the queue.
    fn end(&self) -> u32 {
        self.base + self.data.len() as u32
    }

    /// Whether anything queued is not yet confirmed.
    fn pending(&self) -> bool {
        self.confirmed.prefix() < self.end()
    }

    /// Add `bytes` to the queue.
    fn push(&mut self, bytes: &[u8]) -> Result<(), LinkError> {
        if self.data.len() + bytes.len() > MAX_TRANSFER_BYTES
            || u64::from(self.end()) + bytes.len() as u64 > MAX_STREAM_BYTES
        {
            return Err(LinkError::TooLong);
        }
        self.data.extend_from_slice(bytes);
        Ok(())
    }

    /// Drop confirmed bytes from the front of the queue.
    fn trim(&mut self) {
        let prefix = self.confirmed.prefix().min(self.end());
        if prefix > self.base {
            self.data.drain(..(prefix - self.base) as usize);
            self.base = prefix;
        }
    }
}

#[derive(Clone, Debug)]
enum SlotState {
    Decoded,
    Failed(Option<Vec<f32>>),
}

/// The other station's stream to this one.
#[derive(Clone, Debug)]
struct Inbound {
    top_mode: u8,
    /// Bytes before this offset have been passed to the host.
    base: u32,
    /// The stream from `base`, with holes where `have` has gaps.
    buffer: Vec<u8>,
    have: RangeSet,
    last_burst: Option<u8>,
    slots: Vec<SlotState>,
    slots_code: Option<CodeId>,
    rate: RateControl,
}

impl Inbound {
    fn new(top_mode: u8) -> Self {
        Self {
            rate: RateControl::new(),
            top_mode,
            base: 0,
            buffer: Vec::new(),
            have: RangeSet::new(),
            last_burst: None,
            slots: Vec::new(),
            slots_code: None,
        }
    }

    /// Keep bytes that arrived in a data message.
    fn store(&mut self, offset: u32, bytes: &[u8]) {
        let Some(end) = offset.checked_add(bytes.len() as u32) else {
            return;
        };
        if end <= self.base || (end - self.base) as usize > MAX_TRANSFER_BYTES {
            return;
        }
        let skip = self.base.saturating_sub(offset);
        let start = offset + skip;
        let at = (start - self.base) as usize;
        let need = (end - self.base) as usize;
        if self.buffer.len() < need {
            self.buffer.resize(need, 0);
        }
        self.buffer[at..need].copy_from_slice(&bytes[skip as usize..]);
        self.have.insert(start, end);
    }

    /// Bytes that now follow on from those already passed on, if any.
    fn take_ready(&mut self) -> Option<Vec<u8>> {
        let prefix = self.have.prefix();
        if prefix <= self.base {
            return None;
        }
        let n = (prefix - self.base) as usize;
        let ready: Vec<u8> = self.buffer.drain(..n).collect();
        self.base = prefix;
        Some(ready)
    }
}

#[derive(Clone, Debug)]
struct Calling {
    remote: Callsign,
    session: u8,
    data: Vec<u8>,
    close: bool,
    tries: u32,
    deadline: Option<u64>,
}

#[derive(Clone, Debug)]
struct Holding {
    current: Option<SentBurst>,
    /// Earliest time for the next over.
    due: u64,
    /// When to give up waiting for an acknowledgement.
    deadline: Option<u64>,
    misses: u32,
    /// When this station got the channel.
    since: u64,
}

#[derive(Clone, Debug)]
enum Role {
    /// Holds the channel and sends.
    Holding(Holding),
    /// Sent a turn message; waits for the other station to take the
    /// channel.
    Handing { mode: u8, tries: u32, deadline: u64 },
    /// The other station holds the channel.
    Listening {
        /// Break messages sent, and when to give up on the last one.
        breaking: Option<(u32, u64)>,
    },
}

#[derive(Clone, Debug)]
struct Session {
    remote: Callsign,
    id: u8,
    caller: bool,
    out: Outbound,
    inbound: Inbound,
    role: Role,
    /// The host asked to end the session.
    close: bool,
    /// The other station has asked for the channel since it last had it.
    remote_wants: bool,
    /// The other station has data waiting, as far as this one knows.
    remote_data: bool,
    /// The other station has been heard in the session since the
    /// handshake, so it knows the session is up.
    confirmed: bool,
    /// End of the last over sent or heard.
    last_activity: u64,
    /// SNR of the last over heard.
    last_snr: Option<f32>,
}

impl Session {
    /// Whether this station wants the channel.
    fn wants_turn(&self) -> bool {
        self.out.pending() || self.close
    }
}

#[derive(Clone, Debug)]
struct Closing {
    remote: Callsign,
    session: u8,
    tries: u32,
    due: u64,
    deadline: Option<u64>,
}

#[derive(Clone, Debug)]
enum State {
    Idle,
    Calling(Calling),
    Connected(alloc::boxed::Box<Session>),
    Closing(Closing),
}

#[derive(Clone, Debug)]
struct Reply {
    due: u64,
    kind: OverKind,
    messages: Vec<Message>,
}

/// One station.
#[derive(Clone, Debug)]
pub struct Station {
    config: StationConfig,
    profile: Profile,
    codes: Codes,
    state: State,
    reply: Option<Reply>,
    last_id_ms: Option<u64>,
    /// Last session that ended here, to answer a repeated disconnect.
    last_session: Option<(u8, Callsign)>,
    next_session: u8,
    /// SNR of the last frame heard.
    heard_snr: Option<f32>,
    /// A control message of this session was lost: it was sent again,
    /// or the other station repeated what it answered. Every control
    /// frame until the session ends is in [`CONTROL`].
    control_lost: bool,
    /// Data bursts received in a row in this session in which every
    /// codeword decoded the first time it was sent.
    clean_bursts: u32,
    events: Vec<Event>,
    stats: LinkStats,
}

impl Station {
    /// A station that is listening.
    ///
    /// # Errors
    ///
    /// [`LinkError::BadConfig`] if a setting is out of range.
    pub fn new(config: StationConfig) -> Result<Self, LinkError> {
        if config.top_mode > TOP_MODE
            || config.tries == 0
            || config.id_interval_ms <= ID_LOOKAHEAD_MS
            || config.max_misses == 0
            || config.max_hold_ms == 0
        {
            return Err(LinkError::BadConfig);
        }
        Ok(Self {
            config,
            profile: Profile::WIDE_2300,
            codes: Codes::default(),
            state: State::Idle,
            reply: None,
            last_id_ms: None,
            last_session: None,
            next_session: 1,
            heard_snr: None,
            control_lost: false,
            clean_bursts: 0,
            events: Vec::new(),
            stats: LinkStats::default(),
        })
    }

    /// The settings.
    #[must_use]
    pub fn config(&self) -> &StationConfig {
        &self.config
    }

    /// The PHY profile to make the transmitter and receiver for. The
    /// robust profile's frames share its carriers, so they handle those
    /// too.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Counters so far.
    #[must_use]
    pub fn stats(&self) -> &LinkStats {
        &self.stats
    }

    /// Whether the station is out of any session and has nothing to send.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        matches!(self.state, State::Idle) && self.reply.is_none()
    }

    /// Whether a session is up.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        matches!(self.state, State::Connected(_))
    }

    /// The other station, while calling, connected or closing.
    #[must_use]
    pub fn remote(&self) -> Option<Callsign> {
        match &self.state {
            State::Idle => None,
            State::Calling(c) => Some(c.remote),
            State::Connected(s) => Some(s.remote),
            State::Closing(c) => Some(c.remote),
        }
    }

    /// Whether this station holds the channel in a session.
    #[must_use]
    pub fn is_sending(&self) -> bool {
        matches!(&self.state, State::Connected(s) if matches!(s.role, Role::Holding(_)))
    }

    /// This station's data mode, while connected.
    #[must_use]
    pub fn mode(&self) -> Option<u8> {
        match &self.state {
            State::Connected(s) => Some(s.out.mode),
            _ => None,
        }
    }

    /// Bytes queued for the other station and not yet confirmed.
    #[must_use]
    pub fn queued(&self) -> usize {
        match &self.state {
            State::Calling(c) => c.data.len(),
            State::Connected(s) => {
                (s.out.end() - s.out.confirmed.prefix().min(s.out.end())) as usize
            }
            _ => 0,
        }
    }

    /// Take the events since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.events)
    }

    /// Call `remote` and start a session. Data comes with
    /// [`Station::send`], before or after the session is up.
    ///
    /// # Errors
    ///
    /// [`LinkError::Busy`] if a session is under way.
    pub fn connect(&mut self, remote: Callsign) -> Result<(), LinkError> {
        if !self.is_idle() {
            return Err(LinkError::Busy);
        }
        let session = self.next_session;
        self.next_session = self.next_session.wrapping_add(1);
        self.heard_snr = None;
        self.control_lost = false;
        self.clean_bursts = 0;
        self.state = State::Calling(Calling {
            remote,
            session,
            data: Vec::new(),
            close: false,
            tries: 0,
            deadline: None,
        });
        Ok(())
    }

    /// Add `data` to this station's stream to the other station.
    ///
    /// # Errors
    ///
    /// [`LinkError::NotConnected`] outside a session, and
    /// [`LinkError::TooLong`] if more than [`MAX_TRANSFER_BYTES`] would
    /// wait unconfirmed, or the stream would pass [`MAX_STREAM_BYTES`].
    pub fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        match &mut self.state {
            State::Calling(c) => {
                if c.data.len() + data.len() > MAX_TRANSFER_BYTES {
                    return Err(LinkError::TooLong);
                }
                c.data.extend_from_slice(data);
                Ok(())
            }
            State::Connected(s) => s.out.push(data),
            _ => Err(LinkError::NotConnected),
        }
    }

    /// End the session once everything queued at both ends has gone
    /// through. Does nothing outside a session.
    pub fn disconnect(&mut self) {
        match &mut self.state {
            State::Calling(c) => c.close = true,
            State::Connected(s) => s.close = true,
            _ => {}
        }
    }

    /// When the station next wants [`Station::poll`], in milliseconds,
    /// or `None` while it only waits for the other station.
    #[must_use]
    pub fn wake_ms(&self) -> Option<u64> {
        if let Some(reply) = &self.reply {
            return Some(reply.due);
        }
        match &self.state {
            State::Idle => None,
            State::Calling(c) => Some(c.deadline.unwrap_or(0)),
            State::Connected(s) => Some(match &s.role {
                Role::Holding(h) => match h.deadline {
                    Some(d) => d,
                    None if s.out.pending() || s.remote_wants || s.close => h.due,
                    None => s.last_activity + self.config.idle_timeout_ms,
                },
                Role::Handing { deadline, .. } => *deadline,
                Role::Listening { breaking } => {
                    let drop = s.last_activity + 2 * self.config.idle_timeout_ms;
                    match breaking {
                        Some((_, deadline)) => (*deadline).min(drop),
                        None if s.wants_turn() => {
                            (s.last_activity + self.break_wait_for(s)).min(drop)
                        }
                        None => drop,
                    }
                }
            }),
            State::Closing(c) => Some(c.deadline.unwrap_or(c.due)),
        }
    }

    /// Time to wait for a control answer to an over that ends at `end`.
    fn answer_deadline(&self, end: u64) -> u64 {
        end + 2 * self.config.turnaround_ms + control_ms(2) + ANSWER_SLACK_MS
    }

    /// Time to wait for an answer that may be a data burst.
    fn burst_deadline(&self, end: u64) -> u64 {
        end + 2 * self.config.turnaround_ms + LONGEST_OVER_MS + ANSWER_SLACK_MS
    }

    /// Quiet time after its own last over or the holder's before a
    /// listening station asks for the channel. Longer than the holder
    /// waits for an acknowledgement, so a holder that is still sending
    /// repeats its burst first.
    fn break_wait(&self) -> u64 {
        2 * self.config.turnaround_ms + control_ms(2) + 2 * ANSWER_SLACK_MS
    }

    /// [`Station::break_wait`], or for a called station that has not
    /// heard the caller since the handshake, long enough for the caller
    /// to send its connect request twice more if the accept was lost.
    fn break_wait_for(&self, s: &Session) -> u64 {
        if s.confirmed {
            self.break_wait()
        } else {
            let retry = self.answer_deadline(control_ms(2));
            self.break_wait() + 2 * retry
        }
    }

    fn id_due(&self, now: u64) -> bool {
        self.last_id_ms
            .is_none_or(|t| now + ID_LOOKAHEAD_MS >= t + self.config.id_interval_ms)
    }

    /// The over to send now, if any. Call whenever the channel is clear.
    pub fn poll(&mut self, now: u64) -> Option<Transmission> {
        if let Some(reply) = &self.reply {
            if now < reply.due {
                return None;
            }
            let mut reply = self.reply.take().expect("reply");
            if let State::Connected(s) = &self.state {
                // The host may have queued data or asked to end the
                // session since the acknowledgement was built.
                let wants = s.wants_turn();
                let data = s.out.pending();
                for m in &mut reply.messages {
                    if let Message::Ack(ack) = m {
                        ack.wants_turn = wants;
                        ack.has_data = data;
                    }
                }
            }
            let over = self.send_control(now, reply.kind, reply.messages);
            if let State::Connected(s) = &mut self.state {
                s.last_activity = now + over.duration_ms();
            }
            return Some(over);
        }
        match mem::replace(&mut self.state, State::Idle) {
            State::Idle => None,
            State::Calling(c) => self.poll_calling(now, c),
            State::Connected(s) => self.poll_session(now, s),
            State::Closing(c) => self.poll_closing(now, c),
        }
    }

    fn poll_calling(&mut self, now: u64, mut c: Calling) -> Option<Transmission> {
        if c.deadline.is_some_and(|d| now < d) {
            self.state = State::Calling(c);
            return None;
        }
        if c.tries >= self.config.tries {
            self.events.push(Event::Failed {
                remote: c.remote,
                reason: FailReason::NoAnswer,
            });
            return None;
        }
        c.tries += 1;
        let message = Message::Connect {
            session: c.session,
            from: self.config.call,
            to: c.remote,
            top_mode: self.config.top_mode,
        };
        let over = self.send_control(now, OverKind::Connect, vec![message]);
        c.deadline = Some(self.answer_deadline(now + over.duration_ms()));
        self.state = State::Calling(c);
        Some(over)
    }

    fn poll_closing(&mut self, now: u64, mut c: Closing) -> Option<Transmission> {
        let ready = match c.deadline {
            Some(d) => now >= d,
            None => now >= c.due,
        };
        if !ready {
            self.state = State::Closing(c);
            return None;
        }
        if c.tries >= self.config.tries {
            // The data is through; only the confirmation is missing.
            self.events.push(Event::Disconnected { remote: c.remote });
            return None;
        }
        c.tries += 1;
        self.control_lost |= c.tries > 1;
        let message = Message::Disconnect {
            session: c.session,
            from: self.config.call,
            to: c.remote,
        };
        let over = self.send_control(now, OverKind::Disconnect, vec![message]);
        c.deadline = Some(self.answer_deadline(now + over.duration_ms()));
        self.state = State::Closing(c);
        Some(over)
    }

    fn poll_session(
        &mut self,
        now: u64,
        mut s: alloc::boxed::Box<Session>,
    ) -> Option<Transmission> {
        let over = match mem::replace(&mut s.role, Role::Listening { breaking: None }) {
            Role::Holding(h) => match self.poll_holding(now, &mut s, h) {
                Ok(over) => over,
                // The session ended; a disconnect may be due.
                Err(()) => return self.poll(now),
            },
            Role::Handing {
                mode,
                tries,
                deadline,
            } => {
                if now < deadline {
                    s.role = Role::Handing {
                        mode,
                        tries,
                        deadline,
                    };
                    None
                } else if tries >= self.config.tries {
                    self.fail(&s, FailReason::LinkLost);
                    return None;
                } else {
                    Some(self.send_turn(now, &mut s, mode, tries + 1))
                }
            }
            Role::Listening { breaking } => {
                let drop = s.last_activity + 2 * self.config.idle_timeout_ms;
                match breaking {
                    Some((_, deadline)) if now < deadline => {
                        if now >= drop {
                            self.fail(&s, FailReason::Idle);
                            return None;
                        }
                        s.role = Role::Listening { breaking };
                        None
                    }
                    Some((tries, _)) if tries >= self.config.tries => {
                        self.fail(&s, FailReason::LinkLost);
                        return None;
                    }
                    Some((tries, _)) => Some(self.send_break(now, &mut s, tries + 1)),
                    None if now >= drop => {
                        self.fail(&s, FailReason::Idle);
                        return None;
                    }
                    None if s.wants_turn() && now >= s.last_activity + self.break_wait() => {
                        Some(self.send_break(now, &mut s, 1))
                    }
                    None => None,
                }
            }
        };
        if let Some(over) = &over {
            s.last_activity = now + over.duration_ms();
        }
        self.state = State::Connected(s);
        over
    }

    fn fail(&mut self, s: &Session, reason: FailReason) {
        self.events.push(Event::Failed {
            remote: s.remote,
            reason,
        });
    }

    fn send_turn(&mut self, now: u64, s: &mut Session, mode: u8, tries: u32) -> Transmission {
        self.control_lost |= tries > 1;
        let over = self.send_control(
            now,
            OverKind::Turn,
            vec![Message::Turn {
                session: s.id,
                mode,
                more: s.out.pending(),
            }],
        );
        self.stats.turns += 1;
        s.role = Role::Handing {
            mode,
            tries,
            deadline: self.burst_deadline(now + over.duration_ms()),
        };
        over
    }

    fn send_break(&mut self, now: u64, s: &mut Session, tries: u32) -> Transmission {
        self.control_lost |= tries > 1;
        let over = self.send_control(
            now,
            OverKind::Break,
            vec![Message::Break {
                session: s.id,
                has_data: s.out.pending(),
            }],
        );
        self.stats.breaks += 1;
        s.role = Role::Listening {
            breaking: Some((tries, self.burst_deadline(now + over.duration_ms()))),
        };
        over
    }

    /// Mode of the other station's first burst after a turn, from the
    /// SNR of the last over heard from it and what probing has shown of
    /// that direction.
    fn turn_mode(&self, s: &Session) -> u8 {
        s.last_snr
            .map_or(0, |snr| s.inbound.rate.first_mode(snr))
            .min(s.inbound.top_mode)
    }

    /// The holder's next over. `Err` when the session ended.
    fn poll_holding(
        &mut self,
        now: u64,
        s: &mut Session,
        mut h: Holding,
    ) -> Result<Option<Transmission>, ()> {
        if let Some(deadline) = h.deadline {
            if now < deadline {
                s.role = Role::Holding(h);
                return Ok(None);
            }
            h.deadline = None;
            h.misses += 1;
            self.stats.ack_timeouts += 1;
            if h.misses >= self.config.max_misses {
                self.fail(s, FailReason::LinkLost);
                return Err(());
            }
            let current = h.current.as_mut().expect("a burst awaits its ack");
            if current.repeated {
                // Give up on this burst: start a new one a mode lower,
                // one burst number further on.
                let id = current.id;
                h.current = None;
                s.out.resend.clear();
                s.out.resend_code = None;
                s.out.next_burst = (id + 2) & 15;
                if s.out.mode > 0 {
                    s.out.mode -= 1;
                    self.events.push(Event::ModeChanged { mode: s.out.mode });
                }
            } else {
                current.repeated = true;
                let mut over = current.over.clone();
                if let OverKind::Data { repeat, .. } = &mut over.kind {
                    *repeat = true;
                }
                let mode = current.mode;
                self.stats.burst_repeats += 1;
                self.count_burst(mode, &over);
                let end = now + over.duration_ms();
                h.deadline = Some(self.answer_deadline(end));
                self.count_over(&over);
                s.role = Role::Holding(h);
                return Ok(Some(over));
            }
        } else if now < h.due {
            s.role = Role::Holding(h);
            return Ok(None);
        }

        let pending = s.out.pending();
        // Hand over part way only to a station with data of its own, not
        // to one that only wants to end the session.
        let hold_over = s.remote_wants && s.remote_data && now >= h.since + self.config.max_hold_ms;
        if pending && !hold_over {
            let id_due = self.id_due(now);
            let burst = self
                .build_burst(&mut s.out, s.id, id_due)
                .expect("pending data makes a burst");
            if burst.over.identifies {
                self.last_id_ms = Some(now);
            }
            let over = burst.over.clone();
            self.count_burst(burst.mode, &over);
            self.count_over(&over);
            h.deadline = Some(self.answer_deadline(now + over.duration_ms()));
            h.current = Some(burst);
            s.role = Role::Holding(h);
            return Ok(Some(over));
        }
        let closing = !pending && s.close && !s.remote_wants;
        if closing
            || (!pending && !s.remote_wants && now >= s.last_activity + self.config.idle_timeout_ms)
        {
            self.state = State::Closing(Closing {
                remote: s.remote,
                session: s.id,
                tries: 0,
                due: now,
                deadline: None,
            });
            return Err(());
        }
        if s.remote_wants {
            s.remote_wants = false;
            s.remote_data = false;
            let mode = self.turn_mode(s);
            self.events.push(Event::Turn { sending: false });
            return Ok(Some(self.send_turn(now, s, mode, 1)));
        }
        // Nothing to send and nobody waiting: the channel goes quiet.
        s.role = Role::Holding(h);
        Ok(None)
    }

    fn count_burst(&mut self, mode: u8, over: &Transmission) {
        self.stats.bursts += 1;
        self.stats.bursts_per_mode[usize::from(mode)] += 1;
        self.stats.data_air_ms += over.duration_ms();
    }

    fn count_over(&mut self, over: &Transmission) {
        self.stats.overs += 1;
        self.stats.air_ms += over.duration_ms();
    }

    /// Build the next data burst, or `None` if nothing is left to send.
    fn build_burst(&mut self, out: &mut Outbound, session: u8, id_due: bool) -> Option<SentBurst> {
        let mode = *Mode::get(out.mode);
        let code = mode.code();
        let blocks = usize::from(mode.blocks);
        // An identification due takes a slot; in a mode with one slot per
        // burst it goes in a frame of its own after the data.
        let room = (mode.burst_frames() * blocks - usize::from(id_due)).max(1);
        let total = out.end();
        let mut slots: Vec<Option<Segment>> = Vec::new();

        let resend = mem::take(&mut out.resend);
        if out.resend_code == Some(code) {
            slots.extend(resend.into_iter().take(room).map(Some));
            self.stats.combined_resends += slots.len() as u64;
        }
        out.resend_code = None;

        let mut covered = out.confirmed.clone();
        for seg in slots.iter().flatten() {
            covered.insert(seg.start, seg.end);
        }
        let capacity = mode.data_capacity() as u32;
        'gaps: for (mut a, b) in covered.gaps(total).collect::<Vec<_>>() {
            while a < b {
                if slots.len() >= room {
                    break 'gaps;
                }
                let end = b.min(a + capacity);
                slots.push(Some(segment(out, session, &mode, a, end)));
                a = end;
            }
        }
        if slots.is_empty() {
            return None;
        }
        self.stats.data_codewords += slots.len() as u64;
        let info_len = mode.info_bytes();
        let mut infos: Vec<Vec<u8>> = slots
            .iter()
            .map(|seg| seg.as_ref().expect("data").info.clone())
            .collect();
        if id_due {
            let mut info = vec![0u8; info_len];
            Message::Ident {
                from: self.config.call,
            }
            .encode(&mut info);
            infos.push(info);
            slots.push(None);
        }
        let frames = infos.len().div_ceil(blocks);
        while infos.len() < frames * blocks {
            infos.push(vec![0u8; info_len]);
            slots.push(None);
        }
        let id = out.next_burst;
        let frames: Vec<_> = infos
            .chunks(blocks)
            .enumerate()
            .map(|(f, chunk)| {
                let refs: Vec<&[u8]> = chunk.iter().map(Vec::as_slice).collect();
                let seq = data_sequence(id, f, f + 1 == frames);
                self.codes.encode_frame(&mode, mode.blocks, seq, &refs)
            })
            .collect();
        Some(SentBurst {
            id,
            mode: out.mode,
            slots,
            over: Transmission {
                kind: OverKind::Data {
                    burst: id,
                    mode: out.mode,
                    repeat: false,
                },
                frames,
                identifies: id_due,
            },
            repeated: false,
        })
    }

    /// The control format for an over of `kind`: [`FAST_CONTROL`] once
    /// the other station is heard at [`FAST_CONTROL_MIN_SNR_DB`] or
    /// better, or at [`FAST_CONTROL_CLEAN_SNR_DB`] or better after
    /// [`FAST_CONTROL_CLEAN_BURSTS`] clean data bursts in a row, unless
    /// the over is a connect request or a control message of this
    /// session has gone unanswered; [`CONTROL`] otherwise.
    fn control_mode(&self, kind: OverKind) -> Mode {
        let clean = self.clean_bursts >= FAST_CONTROL_CLEAN_BURSTS;
        let good = self.heard_snr.is_some_and(|snr| {
            snr >= FAST_CONTROL_MIN_SNR_DB || (clean && snr >= FAST_CONTROL_CLEAN_SNR_DB)
        });
        if kind != OverKind::Connect && good && !self.control_lost {
            FAST_CONTROL
        } else {
            CONTROL
        }
    }

    /// Send control messages, adding an identification when one is due
    /// and the messages do not already identify.
    fn send_control(
        &mut self,
        now: u64,
        kind: OverKind,
        mut messages: Vec<Message>,
    ) -> Transmission {
        let mut identifies = messages.iter().any(|m| {
            matches!(
                m,
                Message::Connect { .. }
                    | Message::Accept { .. }
                    | Message::Disconnect { .. }
                    | Message::DisconnectAccept { .. }
                    | Message::Ident { .. }
            )
        });
        if !identifies && self.id_due(now) {
            messages.push(Message::Ident {
                from: self.config.call,
            });
            identifies = true;
        }
        if identifies {
            self.last_id_ms = Some(now);
        }
        let mode = self.control_mode(kind);
        let copies = mode.copies();
        let infos: Vec<Vec<u8>> = messages
            .iter()
            .map(|m| {
                let mut info = vec![0u8; mode.info_bytes()];
                m.encode(&mut info);
                info
            })
            .collect();
        // Each message goes out `copies` times in a row; the interleaver
        // puts the copies at different times in the frame.
        let refs: Vec<&[u8]> = infos
            .iter()
            .flat_map(|info| core::iter::repeat_n(info.as_slice(), copies))
            .collect();
        let frame = self.codes.encode_frame(&mode, refs.len() as u8, 0, &refs);
        let over = Transmission {
            kind,
            frames: vec![frame],
            identifies,
        };
        self.count_over(&over);
        over
    }

    /// Hand over the frames heard in one over from the other station,
    /// which ended at `now`.
    pub fn receive(&mut self, frames: &[RxFrame], now: u64, decoder: &mut dyn CodewordDecoder) {
        if frames.is_empty() {
            return;
        }
        let (control, data): (Vec<&RxFrame>, Vec<&RxFrame>) = frames
            .iter()
            .filter(|f| {
                f.header.rate.is_some()
                    && f.header.redundancy == 0
                    && matches!(f.header.frame_type, FrameType::ArqData | FrameType::Control)
            })
            .partition(|f| f.header.frame_type == FrameType::Control);
        if let Some(f) = control.iter().chain(&data).next() {
            self.heard_snr = Some(f.snr_db);
        }
        if let State::Connected(s) = &mut self.state {
            s.last_activity = now;
            if let Some(f) = control.iter().chain(&data).next() {
                s.last_snr = Some(f.snr_db);
            }
        }
        for frame in control {
            let messages = self.decode_frame(frame, decoder);
            for message in messages.into_iter().flatten() {
                self.handle_control(message, frame.snr_db, now);
            }
        }
        if !data.is_empty() {
            self.receive_burst(&data, now, decoder);
        }
    }

    /// Decode every codeword of a control frame.
    fn decode_frame(
        &mut self,
        frame: &RxFrame,
        decoder: &mut dyn CodewordDecoder,
    ) -> Vec<Option<Message>> {
        let Some(llrs) = self.codes.deinterleave(frame) else {
            return Vec::new();
        };
        let Some(id) = Codes::frame_code(&frame.header) else {
            return Vec::new();
        };
        let code = self.codes.code(id).clone();
        // Add up the copies of each message.
        let copies = if id.2 > 0 { 1 } else { CONTROL_COPIES };
        let n = code.codeword_bits();
        let blocks = usize::from(frame.header.blocks);
        if blocks % copies != 0 {
            return Vec::new();
        }
        let count = blocks / copies;
        let mut summed = vec![0.0f32; count * n];
        for (i, word) in llrs.chunks_exact(n).enumerate() {
            let out = &mut summed[(i / copies) * n..][..n];
            for (o, x) in out.iter_mut().zip(word) {
                *o += x;
            }
        }
        let mut info = vec![0u8; count * code.info_bytes()];
        let mut ok = vec![false; count];
        decoder.decode(&code, &summed, &mut info, &mut ok);
        info.chunks_exact(code.info_bytes())
            .zip(&ok)
            .map(|(info, &ok)| {
                let message = ok.then(|| Message::decode(info)).flatten();
                if message.is_some() {
                    self.stats.decoded += 1;
                } else {
                    self.stats.failed += 1;
                }
                message
            })
            .collect()
    }

    fn handle_control(&mut self, message: Message, snr_db: f32, now: u64) {
        let me = self.config.call;
        let reply_due = now + self.config.turnaround_ms;
        match message {
            Message::Connect {
                session,
                from,
                to,
                top_mode,
            } if to == me => {
                let fresh = match &self.state {
                    State::Idle => true,
                    State::Connected(s) => {
                        if s.remote != from || s.id != session || s.caller {
                            // Busy with another session.
                            return;
                        }
                        // The accept was lost; answer again.
                        self.control_lost = true;
                        false
                    }
                    _ => return,
                };
                if fresh {
                    self.control_lost = false;
                    self.clean_bursts = 0;
                }
                let top = top_mode.min(self.config.top_mode).min(TOP_MODE);
                let mode = snr_ceiling(snr_db, 0).min(top);
                if fresh {
                    self.state = State::Connected(alloc::boxed::Box::new(Session {
                        remote: from,
                        id: session,
                        caller: false,
                        out: Outbound::new(Vec::new()),
                        inbound: Inbound::new(top),
                        role: Role::Listening { breaking: None },
                        close: false,
                        remote_wants: false,
                        remote_data: false,
                        confirmed: false,
                        last_activity: now,
                        last_snr: Some(snr_db),
                    }));
                    self.events.push(Event::Connected {
                        remote: from,
                        caller: false,
                    });
                    self.events.push(Event::Turn { sending: false });
                }
                self.reply = Some(Reply {
                    due: reply_due,
                    kind: OverKind::Accept,
                    messages: vec![Message::Accept {
                        session,
                        from: me,
                        to: from,
                        mode,
                    }],
                });
            }
            Message::Accept {
                session,
                from,
                to,
                mode,
                ..
            } if to == me => {
                let State::Calling(c) = &self.state else {
                    return;
                };
                if c.session != session || c.remote != from {
                    return;
                }
                let State::Calling(c) = mem::replace(&mut self.state, State::Idle) else {
                    unreachable!()
                };
                let mode = mode.min(self.config.top_mode).min(TOP_MODE);
                self.events.push(Event::Connected {
                    remote: from,
                    caller: true,
                });
                self.events.push(Event::Turn { sending: true });
                self.events.push(Event::ModeChanged { mode });
                let mut out = Outbound::new(c.data);
                out.mode = mode;
                self.state = State::Connected(alloc::boxed::Box::new(Session {
                    remote: c.remote,
                    id: c.session,
                    caller: true,
                    out,
                    inbound: Inbound::new(self.config.top_mode),
                    role: Role::Holding(Holding {
                        current: None,
                        due: reply_due,
                        deadline: None,
                        misses: 0,
                        since: now,
                    }),
                    close: c.close,
                    remote_wants: false,
                    remote_data: false,
                    confirmed: true,
                    last_activity: now,
                    last_snr: Some(snr_db),
                }));
            }
            Message::Ack(ack) => self.handle_ack(&ack, now),
            Message::Turn {
                session,
                mode,
                more,
            } => self.handle_turn(session, mode, more, now),
            Message::Break { session, has_data } => {
                let State::Connected(s) = &mut self.state else {
                    return;
                };
                if s.id != session {
                    return;
                }
                s.confirmed = true;
                match &mut s.role {
                    Role::Holding(h) => {
                        s.remote_wants = true;
                        s.remote_data = has_data;
                        if h.current.is_none() {
                            h.due = h.due.max(reply_due);
                        }
                    }
                    // The turn message was lost; send it again soon.
                    Role::Handing { deadline, .. } => *deadline = (*deadline).min(reply_due),
                    Role::Listening { .. } => {}
                }
            }
            Message::Disconnect { session, from, to } if to == me => {
                let matches = match &self.state {
                    State::Connected(s) => s.id == session && s.remote == from,
                    State::Idle => self.last_session == Some((session, from)),
                    _ => false,
                };
                if !matches {
                    return;
                }
                if let State::Idle = self.state {
                    // The disconnect accept was lost.
                    self.control_lost = true;
                }
                if let State::Connected(_) = self.state {
                    self.state = State::Idle;
                    self.last_session = Some((session, from));
                    self.events.push(Event::Disconnected { remote: from });
                }
                self.reply = Some(Reply {
                    due: reply_due,
                    kind: OverKind::DisconnectAccept,
                    messages: vec![Message::DisconnectAccept {
                        session,
                        from: me,
                        to: from,
                    }],
                });
            }
            Message::DisconnectAccept { session, from, to } if to == me => {
                if let State::Closing(c) = &self.state {
                    if c.session == session && c.remote == from {
                        self.events.push(Event::Disconnected { remote: from });
                        self.state = State::Idle;
                    }
                }
            }
            Message::Ident { from } => self.events.push(Event::Identified { call: from }),
            _ => {}
        }
    }

    fn handle_turn(&mut self, session: u8, mode: u8, more: bool, now: u64) {
        let reply_due = now + self.config.turnaround_ms;
        let top = self.config.top_mode;
        let State::Connected(s) = &mut self.state else {
            return;
        };
        if s.id != session {
            return;
        }
        s.confirmed = true;
        match &mut s.role {
            Role::Holding(h) => {
                if h.current.is_some() {
                    // The first burst after the turn was lost: the other
                    // station is still waiting. Send it again now.
                    h.deadline = Some(reply_due);
                } else {
                    // Nothing went out yet, or nothing is left: answer.
                    s.remote_wants = true;
                    h.due = h.due.max(reply_due);
                }
            }
            Role::Handing { .. } | Role::Listening { .. } => {
                let mode = mode.min(top).min(TOP_MODE);
                s.role = Role::Holding(Holding {
                    current: None,
                    due: reply_due,
                    deadline: None,
                    misses: 0,
                    since: now,
                });
                // A station that handed over part way wants it back.
                s.remote_wants = more;
                s.remote_data = more;
                self.events.push(Event::Turn { sending: true });
                if mode != s.out.mode {
                    s.out.mode = mode;
                    self.events.push(Event::ModeChanged { mode });
                }
            }
        }
    }

    fn handle_ack(&mut self, ack: &Ack, now: u64) {
        let turnaround = self.config.turnaround_ms;
        let top = self.config.top_mode;
        let State::Connected(s) = &mut self.state else {
            return;
        };
        let Role::Holding(h) = &mut s.role else {
            return;
        };
        let Some(current) = &h.current else {
            return;
        };
        if ack.session != s.id || ack.burst != current.id || h.deadline.is_none() {
            return;
        }
        let current = h.current.take().expect("current burst");
        let out = &mut s.out;
        let mut resend = Vec::new();
        for (i, slot) in current.slots.into_iter().enumerate() {
            let Some(seg) = slot else { continue };
            if i < 64 && ack.decoded >> i & 1 == 1 {
                out.confirmed.insert(seg.start, seg.end);
            } else {
                resend.push(seg);
            }
        }
        out.confirmed.insert(0, ack.prefix.min(out.end()));
        resend.retain(|seg| !out.confirmed.contains(seg.start, seg.end));
        out.resend = resend;
        out.resend_code = Some(Mode::get(current.mode).code());
        out.next_burst = (current.id + 1) & 15;
        out.trim();
        h.deadline = None;
        h.misses = 0;
        h.due = now + turnaround;
        s.remote_wants = ack.wants_turn;
        s.remote_data = ack.has_data;
        let prefix = out.confirmed.prefix().min(out.end());
        if prefix > out.reported {
            out.reported = prefix;
            self.events.push(Event::Delivered {
                remote: s.remote,
                bytes: u64::from(prefix),
            });
        }
        let mode = ack.mode.min(top).min(TOP_MODE);
        if mode != out.mode {
            out.mode = mode;
            self.events.push(Event::ModeChanged { mode });
        }
    }

    fn receive_burst(&mut self, frames: &[&RxFrame], now: u64, decoder: &mut dyn CodewordDecoder) {
        let State::Connected(mut s) = mem::replace(&mut self.state, State::Idle) else {
            return;
        };
        match s.role {
            Role::Holding(_) => {
                // Not expected while this station holds the channel.
                self.state = State::Connected(s);
                return;
            }
            Role::Handing { .. } => {
                // The other station took the channel.
                s.role = Role::Listening { breaking: None };
            }
            Role::Listening { .. } => {
                // A burst answers any break message.
                s.role = Role::Listening { breaking: None };
            }
        }
        s.confirmed = true;
        let r = &mut s.inbound;
        let first = frames[0];
        let Some(mode_index) = MODES.iter().position(|m| m.matches(&first.header)) else {
            self.state = State::Connected(s);
            return;
        };
        let mode = MODES[mode_index];
        let code = mode.code();
        let blocks = usize::from(mode.blocks);
        let (burst, _, _) = split_sequence(first.header.sequence);
        let frames: Vec<&RxFrame> = frames
            .iter()
            .copied()
            .filter(|f| mode.matches(&f.header) && split_sequence(f.header.sequence).0 == burst)
            .collect();

        // Line up what was kept from before with this burst's codewords.
        let same_code = r.slots_code == Some(code);
        let old = mem::take(&mut r.slots);
        let (repeat, prior) = match r.last_burst {
            Some(b) if b == burst => (true, if same_code { old } else { Vec::new() }),
            Some(b) if (b + 1) & 15 == burst && same_code => (
                false,
                old.into_iter()
                    .filter(|s| matches!(s, SlotState::Failed(_)))
                    .collect(),
            ),
            _ => (false, Vec::new()),
        };
        // A burst sent again means the acknowledgement was lost.
        self.control_lost |= repeat;
        let mut heard_frames = 0;
        let mut known_frames = None;
        for f in &frames {
            let (_, index, last) = split_sequence(f.header.sequence);
            heard_frames = heard_frames.max(index + 1);
            if last {
                known_frames = Some(index + 1);
            }
        }
        let mut count = known_frames.unwrap_or(heard_frames) * blocks;
        if repeat {
            count = count.max(prior.len());
        }
        let mut slots: Vec<SlotState> = prior;
        slots.truncate(count);
        slots.resize(count, SlotState::Failed(None));

        // Gather the codewords to decode, combined with what was kept.
        let ldpc = self.codes.code(code).clone();
        let n = ldpc.codeword_bits();
        let mut jobs: Vec<usize> = Vec::new();
        let mut combined: Vec<bool> = Vec::new();
        let mut llrs: Vec<f32> = Vec::new();
        let mut snr_sum = 0.0;
        for f in &frames {
            snr_sum += f.snr_db;
            let (_, index, _) = split_sequence(f.header.sequence);
            let Some(words) = self.codes.deinterleave(f) else {
                continue;
            };
            for (b, word) in words.chunks_exact(n).enumerate() {
                let slot = index * blocks + b;
                let Some(state) = slots.get(slot) else {
                    continue;
                };
                match state {
                    SlotState::Decoded => {}
                    SlotState::Failed(kept) => {
                        let start = llrs.len();
                        llrs.extend_from_slice(word);
                        if let Some(kept) = kept {
                            for (x, k) in llrs[start..].iter_mut().zip(kept) {
                                *x += k;
                            }
                        }
                        jobs.push(slot);
                        combined.push(kept.is_some());
                    }
                }
            }
        }
        let k = ldpc.info_bytes();
        let mut info = vec![0u8; jobs.len() * k];
        let mut ok = vec![false; jobs.len()];
        decoder.decode(&ldpc, &llrs, &mut info, &mut ok);
        for (j, &slot) in jobs.iter().enumerate() {
            let message = ok[j]
                .then(|| Message::decode(&info[j * k..(j + 1) * k]))
                .flatten();
            match message {
                Some(message) => {
                    self.stats.decoded += 1;
                    if combined[j] {
                        self.stats.combined_recoveries += 1;
                    }
                    slots[slot] = SlotState::Decoded;
                    match message {
                        Message::Data {
                            session,
                            offset,
                            bytes,
                        } if session == s.id => s.inbound.store(offset, &bytes),
                        Message::Ident { from } => {
                            self.events.push(Event::Identified { call: from });
                        }
                        _ => {}
                    }
                }
                None => {
                    self.stats.failed += 1;
                    slots[slot] = SlotState::Failed(Some(llrs[j * n..(j + 1) * n].to_vec()));
                }
            }
        }

        let r = &mut s.inbound;
        let failed = slots
            .iter()
            .filter(|s| matches!(s, SlotState::Failed(_)))
            .count();
        let snr = (!frames.is_empty()).then(|| snr_sum / frames.len() as f32);
        let quality = BurstQuality {
            snr_db: snr,
            slots: slots.len(),
            failed,
        };
        let next = r.rate.next(mode_index as u8, &quality, r.top_mode);
        if r.rate.probing().is_some() {
            self.stats.probes += 1;
        }
        let first_try = !repeat && combined.iter().all(|&c| !c);
        if failed == 0 && first_try {
            self.clean_bursts = self.clean_bursts.saturating_add(1);
        } else {
            self.clean_bursts = 0;
        }
        let mut decoded = 0u64;
        for (i, s) in slots.iter().enumerate().take(64) {
            if matches!(s, SlotState::Decoded) {
                decoded |= 1 << i;
            }
        }
        if let Some(data) = r.take_ready() {
            self.events.push(Event::Received {
                remote: s.remote,
                data,
            });
        }
        let r = &mut s.inbound;
        let ack = Ack {
            session: s.id,
            burst,
            decoded,
            prefix: r.have.prefix(),
            mode: next,
            snr_half_db: snr.map_or(i8::MIN, half_db),
            wants_turn: false,
            has_data: false,
        };
        r.slots = slots;
        r.slots_code = Some(code);
        r.last_burst = Some(burst);
        let ack = Ack {
            wants_turn: s.wants_turn(),
            has_data: s.out.pending(),
            ..ack
        };
        self.reply = Some(Reply {
            due: now + self.config.turnaround_ms,
            kind: OverKind::Ack,
            messages: vec![Message::Ack(ack)],
        });
        self.state = State::Connected(s);
    }
}

/// A codeword of `out`'s stream from `start` to `end`.
fn segment(out: &Outbound, session: u8, mode: &Mode, start: u32, end: u32) -> Segment {
    let mut info = vec![0u8; mode.info_bytes()];
    let ok = Message::Data {
        session,
        offset: start,
        bytes: out.data[(start - out.base) as usize..(end - out.base) as usize].to_vec(),
    }
    .encode(&mut info);
    debug_assert!(ok);
    Segment { start, end, info }
}

/// Air time of a control over of `messages` messages in the longer
/// control format, [`CONTROL`], in milliseconds.
fn control_ms(messages: u8) -> u64 {
    let mut header = CONTROL.header(0);
    header.blocks = messages * CONTROL.copies() as u8;
    let samples = thalweg_phy::tx::frame_len(&header) as u64;
    (samples * 1000).div_ceil(u64::from(thalweg_phy::AUDIO_RATE))
}

/// An SNR in half-decibel steps, rounded and limited to the field.
fn half_db(snr_db: f32) -> i8 {
    let v = (snr_db * 2.0).clamp(-127.0, 127.0);
    // `as` truncates toward zero; adding a half first rounds.
    (if v >= 0.0 { v + 0.5 } else { v - 0.5 }) as i8
}
