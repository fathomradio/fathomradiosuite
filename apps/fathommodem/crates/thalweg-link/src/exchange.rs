// SPDX-License-Identifier: GPL-2.0-or-later

//! Two stations on one half-duplex channel, for simulation and tests.
//!
//! [`run`] takes turns between two [`Station`]s on a shared clock. Only
//! one station sends at a time: when both want the channel, the one
//! that asked first gets it, and the other hears the over instead. The
//! caller supplies the channel, which turns each over into the frames
//! the other station's PHY found in it, so the same driver serves a
//! perfect channel in unit tests and the full PHY and channel simulator
//! in the runtime.

use alloc::vec::Vec;

use thalweg_phy::RxFrame;

use crate::codec::{CodewordDecoder, OverKind, Transmission};
use crate::station::Station;

/// Which station sent an over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The first station.
    A,
    /// The second station.
    B,
}

/// One over on the channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    /// Who sent it.
    pub from: Side,
    /// When it started, in milliseconds.
    pub start_ms: u64,
    /// When it ended, in milliseconds.
    pub end_ms: u64,
    /// What it carried.
    pub kind: OverKind,
    /// Frames sent.
    pub frames_sent: usize,
    /// Frames the other station's PHY found.
    pub frames_heard: usize,
    /// Whether it included a station identification.
    pub identifies: bool,
}

/// What happened in a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    /// Every over, in order.
    pub overs: Vec<Over>,
    /// Clock when the run stopped, in milliseconds.
    pub end_ms: u64,
    /// Whether the run stopped at the time limit with a station still
    /// busy.
    pub timed_out: bool,
}

/// Run `a` and `b` from `start_ms` until both are idle or the clock
/// passes `limit_ms`. `channel` turns an over from one side into the
/// frames heard at the other.
pub fn run<C>(
    a: &mut Station,
    b: &mut Station,
    start_ms: u64,
    limit_ms: u64,
    channel: &mut C,
    decoder: &mut dyn CodewordDecoder,
) -> Log
where
    C: FnMut(Side, &Transmission) -> Vec<RxFrame>,
{
    run_with(
        a,
        b,
        start_ms,
        limit_ms,
        channel,
        decoder,
        &mut |_, _, _| {},
    )
}

/// [`run`], calling `host` with both stations and the clock after each
/// over has been heard, so a test or simulation can act as each
/// station's host: take events, queue data, or ask to disconnect.
pub fn run_with<C, H>(
    a: &mut Station,
    b: &mut Station,
    start_ms: u64,
    limit_ms: u64,
    channel: &mut C,
    decoder: &mut dyn CodewordDecoder,
    host: &mut H,
) -> Log
where
    C: FnMut(Side, &Transmission) -> Vec<RxFrame>,
    H: FnMut(&mut Station, &mut Station, u64),
{
    host(a, b, start_ms);
    let mut log = Log::default();
    let mut now = start_ms;
    loop {
        let wakes = [a.wake_ms(), b.wake_ms()];
        let next = match wakes {
            [None, None] => break,
            [Some(x), None] | [None, Some(x)] => x,
            [Some(x), Some(y)] => x.min(y),
        };
        now = now.max(next);
        if now > limit_ms {
            log.timed_out = true;
            break;
        }
        // The station that asked first goes first.
        let order = if wakes[1].is_some_and(|y| wakes[0].is_none_or(|x| y < x)) {
            [Side::B, Side::A]
        } else {
            [Side::A, Side::B]
        };
        let mut sent = false;
        for side in order {
            let (me, other) = match side {
                Side::A => (&mut *a, &mut *b),
                Side::B => (&mut *b, &mut *a),
            };
            let Some(over) = me.poll(now) else {
                continue;
            };
            let end = now + over.duration_ms(me.profile());
            let frames = channel(side, &over);
            other.receive(&frames, end, decoder);
            log.overs.push(Over {
                from: side,
                start_ms: now,
                end_ms: end,
                kind: over.kind,
                frames_sent: over.frames.len(),
                frames_heard: frames.len(),
                identifies: over.identifies,
            });
            now = end;
            sent = true;
            break;
        }
        host(a, b, now);
        if !sent {
            // A timer fired that needed no over.
            now += 1;
        }
    }
    log.end_ms = now;
    log
}
