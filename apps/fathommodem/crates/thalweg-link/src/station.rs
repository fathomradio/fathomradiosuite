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
//! Control messages go out in the [`CONTROL`] format, each one twice in
//! the same frame (see [`CONTROL_COPIES`]).
//!
//! 1. The caller sends a connect request with both callsigns, in the
//!    control format, and repeats it until accepted or out of tries.
//! 2. The called station answers with a connect accept that names the
//!    first data mode, chosen from the SNR of the request.
//! 3. The caller sends data bursts; the called station acknowledges
//!    each one. A burst is up to eight frames in one mode; the
//!    acknowledgement says which codewords decoded, how much of the
//!    transfer has arrived in one piece, and the mode for the next
//!    burst.
//! 4. Once the receiver reports the transfer complete, the caller sends
//!    a disconnect, and the called station confirms it.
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
//! codewords of the new mode instead.
//!
//! If the sender hears no acknowledgement, it sends the same burst
//! again, with the same burst number, and the receiver combines every
//! codeword it still lacks. If that goes unanswered as well, the sender
//! drops a mode and starts a new burst, skipping a burst number so the
//! receiver knows not to line up its kept codewords with it.

use alloc::vec;
use alloc::vec::Vec;
use core::mem;

use thalweg_fec::BlockSize;
use thalweg_phy::{Profile, RxFrame};

use crate::callsign::Callsign;
use crate::codec::{data_sequence, split_sequence, Codes, CodewordDecoder, OverKind, Transmission};
use crate::error::LinkError;
use crate::message::{Ack, Message, VERSION};
use crate::mode::{next_mode, snr_ceiling, BurstQuality, CodeId, Mode, CONTROL, MODES, TOP_MODE};
use crate::ranges::RangeSet;

/// Largest transfer one session carries, in bytes.
pub const MAX_TRANSFER_BYTES: usize = 1 << 24;

/// Copies of each control message in a control frame. The receiver adds
/// their soft values before decoding, for about 3 dB more margin than
/// the data in the most robust mode.
pub const CONTROL_COPIES: usize = 2;

/// Extra time a station waits for an answer beyond the answer's own
/// air time and two turnarounds, in milliseconds.
const ANSWER_SLACK_MS: u64 = 500;

/// An over that starts this close to the end of the identification
/// interval identifies, so that no over ends past it. Longer than any
/// over.
const ID_LOOKAHEAD_MS: u64 = crate::mode::BURST_TARGET_MS + 4000;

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
    /// Connect and disconnect requests sent before giving up.
    pub tries: u32,
    /// Bursts in a row without an acknowledgement before the sender
    /// gives up.
    pub max_misses: u32,
    /// Silence after which a receiving station drops the session, in
    /// milliseconds.
    pub idle_timeout_ms: u64,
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
        }
    }
}

/// Why a session ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailReason {
    /// The called station never answered.
    NoAnswer,
    /// Too many bursts went unacknowledged.
    LinkLost,
    /// Nothing was heard from the sender for too long.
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
    /// The whole transfer arrived.
    Received {
        /// The sending station.
        remote: Callsign,
        /// The data.
        data: Vec<u8>,
    },
    /// The receiver confirmed the whole transfer.
    Delivered {
        /// The receiving station.
        remote: Callsign,
        /// Bytes delivered.
        bytes: usize,
    },
    /// The sender changed data mode.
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
    /// Data bursts sent in each mode.
    pub bursts_per_mode: [u64; MODES.len()],
}

/// A codeword of file data, kept until it is acknowledged.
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
    /// File data per codeword; `None` for identification and fill.
    slots: Vec<Option<Segment>>,
    over: Transmission,
    repeated: bool,
}

#[derive(Clone, Debug)]
struct Calling {
    remote: Callsign,
    session: u8,
    data: Vec<u8>,
    tries: u32,
    deadline: Option<u64>,
}

#[derive(Clone, Debug)]
struct Sending {
    remote: Callsign,
    session: u8,
    data: Vec<u8>,
    mode: u8,
    confirmed: RangeSet,
    /// Codewords of the last burst that did not decode, in order.
    resend: Vec<Segment>,
    resend_code: Option<CodeId>,
    next_burst: u8,
    current: Option<SentBurst>,
    due: u64,
    deadline: Option<u64>,
    misses: u32,
}

#[derive(Clone, Debug)]
enum SlotState {
    Decoded,
    Failed(Option<Vec<f32>>),
}

#[derive(Clone, Debug)]
struct Receiving {
    remote: Callsign,
    session: u8,
    top_mode: u8,
    buffer: Vec<u8>,
    have: RangeSet,
    total: Option<u32>,
    complete: bool,
    last_burst: Option<u8>,
    slots: Vec<SlotState>,
    slots_code: Option<CodeId>,
    last_heard: u64,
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
    Sending(Sending),
    Receiving(Receiving),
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
            events: Vec::new(),
            stats: LinkStats::default(),
        })
    }

    /// The settings.
    #[must_use]
    pub fn config(&self) -> &StationConfig {
        &self.config
    }

    /// The PHY profile.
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

    /// The sender's current data mode, while sending.
    #[must_use]
    pub fn mode(&self) -> Option<u8> {
        match &self.state {
            State::Sending(s) => Some(s.mode),
            _ => None,
        }
    }

    /// Take the events since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.events)
    }

    /// Start a session with `remote` to send `data`.
    ///
    /// # Errors
    ///
    /// [`LinkError::Busy`] if a session is under way, and
    /// [`LinkError::TooLong`] if `data` is over [`MAX_TRANSFER_BYTES`].
    pub fn connect(&mut self, remote: Callsign, data: Vec<u8>) -> Result<(), LinkError> {
        if !self.is_idle() {
            return Err(LinkError::Busy);
        }
        if data.len() > MAX_TRANSFER_BYTES {
            return Err(LinkError::TooLong);
        }
        let session = self.next_session;
        self.next_session = self.next_session.wrapping_add(1);
        self.state = State::Calling(Calling {
            remote,
            session,
            data,
            tries: 0,
            deadline: None,
        });
        Ok(())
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
            State::Sending(s) => Some(s.deadline.unwrap_or(s.due)),
            State::Receiving(r) => Some(r.last_heard + self.config.idle_timeout_ms),
            State::Closing(c) => Some(c.deadline.unwrap_or(c.due)),
        }
    }

    /// Time to wait for an answer to an over that ends at `end`.
    fn answer_deadline(&self, end: u64) -> u64 {
        end + 2 * self.config.turnaround_ms
            + control_ms(&self.profile, 2 * CONTROL_COPIES as u8)
            + ANSWER_SLACK_MS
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
            let reply = self.reply.take().expect("reply");
            return Some(self.send_control(now, reply.kind, reply.messages));
        }
        match mem::replace(&mut self.state, State::Idle) {
            State::Idle => None,
            State::Calling(c) => self.poll_calling(now, c),
            State::Sending(s) => self.poll_sending(now, s),
            State::Receiving(r) => {
                if now >= r.last_heard + self.config.idle_timeout_ms {
                    self.events.push(Event::Failed {
                        remote: r.remote,
                        reason: FailReason::Idle,
                    });
                } else {
                    self.state = State::Receiving(r);
                }
                None
            }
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
            version: VERSION,
            session: c.session,
            from: self.config.call,
            to: c.remote,
            top_mode: self.config.top_mode,
        };
        let over = self.send_control(now, OverKind::Connect, vec![message]);
        c.deadline = Some(self.answer_deadline(now + over.duration_ms(&self.profile)));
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
        let message = Message::Disconnect {
            session: c.session,
            from: self.config.call,
            to: c.remote,
        };
        let over = self.send_control(now, OverKind::Disconnect, vec![message]);
        c.deadline = Some(self.answer_deadline(now + over.duration_ms(&self.profile)));
        self.state = State::Closing(c);
        Some(over)
    }

    fn poll_sending(&mut self, now: u64, mut s: Sending) -> Option<Transmission> {
        if let Some(deadline) = s.deadline {
            if now < deadline {
                self.state = State::Sending(s);
                return None;
            }
            s.deadline = None;
            s.misses += 1;
            self.stats.ack_timeouts += 1;
            if s.misses >= self.config.max_misses {
                self.events.push(Event::Failed {
                    remote: s.remote,
                    reason: FailReason::LinkLost,
                });
                return None;
            }
            let current = s.current.as_mut().expect("a burst awaits its ack");
            if current.repeated {
                // Give up on this burst: start a new one a mode lower,
                // one burst number further on.
                let id = current.id;
                s.current = None;
                s.resend.clear();
                s.resend_code = None;
                s.next_burst = (id + 2) & 15;
                if s.mode > 0 {
                    s.mode -= 1;
                    self.events.push(Event::ModeChanged { mode: s.mode });
                }
            } else {
                current.repeated = true;
                let mut over = current.over.clone();
                if let OverKind::Data { repeat, .. } = &mut over.kind {
                    *repeat = true;
                }
                self.stats.burst_repeats += 1;
                self.count_burst(current.mode);
                let end = now + over.duration_ms(&self.profile);
                s.deadline = Some(self.answer_deadline(end));
                self.count_over(&over);
                self.state = State::Sending(s);
                return Some(over);
            }
        } else if now < s.due {
            self.state = State::Sending(s);
            return None;
        }
        let id_due = self.id_due(now);
        let Some(burst) = self.build_burst(&mut s, id_due) else {
            // Everything is confirmed.
            self.events.push(Event::Delivered {
                remote: s.remote,
                bytes: s.data.len(),
            });
            self.state = State::Closing(Closing {
                remote: s.remote,
                session: s.session,
                tries: 0,
                due: now,
                deadline: None,
            });
            return self.poll(now);
        };
        if burst.over.identifies {
            self.last_id_ms = Some(now);
        }
        let over = burst.over.clone();
        self.count_burst(burst.mode);
        self.count_over(&over);
        s.deadline = Some(self.answer_deadline(now + over.duration_ms(&self.profile)));
        s.current = Some(burst);
        self.state = State::Sending(s);
        Some(over)
    }

    fn count_burst(&mut self, mode: u8) {
        self.stats.bursts += 1;
        self.stats.bursts_per_mode[usize::from(mode)] += 1;
    }

    fn count_over(&mut self, over: &Transmission) {
        self.stats.overs += 1;
        self.stats.air_ms += over.duration_ms(&self.profile);
    }

    /// Build the next data burst, or `None` if nothing is left to send.
    fn build_burst(&mut self, s: &mut Sending, id_due: bool) -> Option<SentBurst> {
        let mode = *Mode::get(s.mode);
        let code = mode.code();
        let blocks = usize::from(mode.blocks);
        let room = mode.burst_frames(&self.profile) * blocks - usize::from(id_due);
        let total = s.data.len() as u32;
        let mut slots: Vec<Option<Segment>> = Vec::new();

        let resend = mem::take(&mut s.resend);
        if s.resend_code == Some(code) {
            slots.extend(resend.into_iter().take(room).map(Some));
            self.stats.combined_resends += slots.len() as u64;
        }
        s.resend_code = None;

        let mut covered = s.confirmed.clone();
        for seg in slots.iter().flatten() {
            covered.insert(seg.start, seg.end);
        }
        let capacity = mode.data_capacity() as u32;
        if total == 0 {
            if slots.is_empty() && s.confirmed.is_empty() {
                slots.push(Some(self.segment(s, &mode, 0, 0)));
            }
        } else {
            'gaps: for (mut a, b) in covered.gaps(total).collect::<Vec<_>>() {
                while a < b {
                    if slots.len() >= room {
                        break 'gaps;
                    }
                    let end = b.min(a + capacity);
                    slots.push(Some(self.segment(s, &mode, a, end)));
                    a = end;
                }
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
        let id = s.next_burst;
        let frames: Vec<_> = infos
            .chunks(blocks)
            .enumerate()
            .map(|(f, chunk)| {
                let refs: Vec<&[u8]> = chunk.iter().map(Vec::as_slice).collect();
                let seq = data_sequence(id, f, f + 1 == frames);
                self.codes
                    .encode_frame(&self.profile, &mode, mode.blocks, seq, &refs)
            })
            .collect();
        Some(SentBurst {
            id,
            mode: s.mode,
            slots,
            over: Transmission {
                kind: OverKind::Data {
                    burst: id,
                    mode: s.mode,
                    repeat: false,
                },
                frames,
                identifies: id_due,
            },
            repeated: false,
        })
    }

    fn segment(&self, s: &Sending, mode: &Mode, start: u32, end: u32) -> Segment {
        let mut info = vec![0u8; mode.info_bytes()];
        let ok = Message::Data {
            session: s.session,
            offset: start,
            last: end as usize == s.data.len(),
            bytes: s.data[start as usize..end as usize].to_vec(),
        }
        .encode(&mut info);
        debug_assert!(ok);
        Segment { start, end, info }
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
        let mode = CONTROL;
        let infos: Vec<Vec<u8>> = messages
            .iter()
            .map(|m| {
                let mut info = vec![0u8; mode.info_bytes()];
                m.encode(&mut info);
                info
            })
            .collect();
        // Each message goes out CONTROL_COPIES times in a row; the
        // interleaver puts the copies at different times in the frame.
        let refs: Vec<&[u8]> = infos
            .iter()
            .flat_map(|info| core::iter::repeat_n(info.as_slice(), CONTROL_COPIES))
            .collect();
        let frame = self
            .codes
            .encode_frame(&self.profile, &mode, refs.len() as u8, 0, &refs);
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
        if let State::Receiving(r) = &mut self.state {
            r.last_heard = now;
        }
        let (control, data): (Vec<&RxFrame>, Vec<&RxFrame>) = frames
            .iter()
            .filter(|f| f.header.rate.is_some())
            .partition(|f| f.header.block_size == BlockSize::Short);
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
        let code = self
            .codes
            .code((frame.header.rate.expect("coded"), frame.header.block_size))
            .clone();
        // Add up the copies of each message.
        let n = code.codeword_bits();
        let blocks = usize::from(frame.header.blocks);
        if blocks % CONTROL_COPIES != 0 {
            return Vec::new();
        }
        let count = blocks / CONTROL_COPIES;
        let mut summed = vec![0.0f32; count * n];
        for (i, word) in llrs.chunks_exact(n).enumerate() {
            let out = &mut summed[(i / CONTROL_COPIES) * n..][..n];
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
                version,
                session,
                from,
                to,
                top_mode,
            } if to == me && version == VERSION => {
                let fresh = match &self.state {
                    State::Idle => true,
                    State::Receiving(r) => {
                        if r.remote != from || r.session != session {
                            // Busy with another session.
                            return;
                        }
                        false
                    }
                    _ => return,
                };
                let top = top_mode.min(self.config.top_mode).min(TOP_MODE);
                let mode = snr_ceiling(snr_db, 0).min(top);
                if fresh {
                    self.state = State::Receiving(Receiving {
                        remote: from,
                        session,
                        top_mode: top,
                        buffer: Vec::new(),
                        have: RangeSet::new(),
                        total: None,
                        complete: false,
                        last_burst: None,
                        slots: Vec::new(),
                        slots_code: None,
                        last_heard: now,
                    });
                    self.events.push(Event::Connected {
                        remote: from,
                        caller: false,
                    });
                }
                self.reply = Some(Reply {
                    due: reply_due,
                    kind: OverKind::Accept,
                    messages: vec![Message::Accept {
                        version: VERSION,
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
                self.events.push(Event::ModeChanged { mode });
                self.state = State::Sending(Sending {
                    remote: c.remote,
                    session: c.session,
                    data: c.data,
                    mode,
                    confirmed: RangeSet::new(),
                    resend: Vec::new(),
                    resend_code: None,
                    next_burst: 0,
                    current: None,
                    due: reply_due,
                    deadline: None,
                    misses: 0,
                });
            }
            Message::Ack(ack) => self.handle_ack(&ack, now),
            Message::Disconnect { session, from, to } if to == me => {
                let matches = match &self.state {
                    State::Receiving(r) => r.session == session && r.remote == from,
                    State::Idle => self.last_session == Some((session, from)),
                    _ => false,
                };
                if !matches {
                    return;
                }
                if let State::Receiving(_) = self.state {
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

    fn handle_ack(&mut self, ack: &Ack, now: u64) {
        let State::Sending(s) = &mut self.state else {
            return;
        };
        let Some(current) = &s.current else {
            return;
        };
        if ack.session != s.session || ack.burst != current.id || s.deadline.is_none() {
            return;
        }
        let current = s.current.take().expect("current burst");
        let mut resend = Vec::new();
        for (i, slot) in current.slots.into_iter().enumerate() {
            let Some(seg) = slot else { continue };
            if i < 64 && ack.decoded >> i & 1 == 1 {
                s.confirmed.insert(seg.start, seg.end);
            } else {
                resend.push(seg);
            }
        }
        s.confirmed.insert(0, ack.prefix.min(s.data.len() as u32));
        resend.retain(|seg| seg.start == seg.end || !s.confirmed.contains(seg.start, seg.end));
        s.resend = resend;
        s.resend_code = Some(Mode::get(current.mode).code());
        s.next_burst = (current.id + 1) & 15;
        s.deadline = None;
        s.misses = 0;
        s.due = now + self.config.turnaround_ms;
        let mode = ack.mode.min(self.config.top_mode).min(TOP_MODE);
        if mode != s.mode {
            s.mode = mode;
            self.events.push(Event::ModeChanged { mode });
        }
        if ack.complete {
            self.events.push(Event::Delivered {
                remote: s.remote,
                bytes: s.data.len(),
            });
            self.state = State::Closing(Closing {
                remote: s.remote,
                session: s.session,
                tries: 0,
                due: now + self.config.turnaround_ms,
                deadline: None,
            });
        }
    }

    fn receive_burst(&mut self, frames: &[&RxFrame], now: u64, decoder: &mut dyn CodewordDecoder) {
        let State::Receiving(mut r) = mem::replace(&mut self.state, State::Idle) else {
            return;
        };
        let first = frames[0];
        let Some(mode_index) = MODES.iter().position(|m| m.matches(&first.header)) else {
            self.state = State::Receiving(r);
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
        let n = mode.block_size.codeword_bits();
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
        let ldpc = self.codes.code(code).clone();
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
                            last,
                            bytes,
                        } if session == r.session => store(&mut r, offset, last, &bytes),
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
        let next = next_mode(mode_index as u8, &quality, r.top_mode);
        let mut decoded = 0u64;
        for (i, s) in slots.iter().enumerate().take(64) {
            if matches!(s, SlotState::Decoded) {
                decoded |= 1 << i;
            }
        }
        if !r.complete {
            if let Some(total) = r.total {
                if r.have.contains(0, total) {
                    r.complete = true;
                    let mut data = mem::take(&mut r.buffer);
                    data.truncate(total as usize);
                    self.events.push(Event::Received {
                        remote: r.remote,
                        data,
                    });
                }
            }
        }
        let ack = Ack {
            session: r.session,
            burst,
            decoded,
            prefix: if r.complete {
                r.total.unwrap_or(0)
            } else {
                r.have.prefix()
            },
            mode: next,
            snr_half_db: snr.map_or(i8::MIN, half_db),
            complete: r.complete,
        };
        r.slots = slots;
        r.slots_code = Some(code);
        r.last_burst = Some(burst);
        self.reply = Some(Reply {
            due: now + self.config.turnaround_ms,
            kind: OverKind::Ack,
            messages: vec![Message::Ack(ack)],
        });
        self.state = State::Receiving(r);
    }
}

/// Keep file bytes that arrived in a data message.
fn store(r: &mut Receiving, offset: u32, last: bool, bytes: &[u8]) {
    if r.complete {
        return;
    }
    let Some(end) = offset.checked_add(bytes.len() as u32) else {
        return;
    };
    if end as usize > MAX_TRANSFER_BYTES || r.total.is_some_and(|t| end > t) {
        return;
    }
    if last {
        r.total = Some(end);
    }
    if r.buffer.len() < end as usize {
        r.buffer.resize(end as usize, 0);
    }
    r.buffer[offset as usize..end as usize].copy_from_slice(bytes);
    r.have.insert(offset, end);
}

/// Air time of a control over of `blocks` codewords, in milliseconds.
fn control_ms(profile: &Profile, blocks: u8) -> u64 {
    let mut header = CONTROL.header(profile, 0);
    header.blocks = blocks;
    let samples = thalweg_phy::tx::frame_len(profile, &header) as u64;
    (samples * 1000).div_ceil(u64::from(thalweg_phy::AUDIO_RATE))
}

/// An SNR in half-decibel steps, rounded and limited to the field.
fn half_db(snr_db: f32) -> i8 {
    let v = (snr_db * 2.0).clamp(-127.0, 127.0);
    // `as` truncates toward zero; adding a half first rounds.
    (if v >= 0.0 { v + 0.5 } else { v - 0.5 }) as i8
}
