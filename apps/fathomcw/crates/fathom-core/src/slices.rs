//! Copy a long recording in overlapping slices.
//!
//! Read as a whole, a station that sends for a few seconds is lost in the
//! average of an hour, and the time a read takes grows faster than the
//! recording. Each slice reads the seconds it shares with the one before from
//! the start again, so the two copies are joined where both of them pause, at
//! a word gap when there is one.

use crate::analyze::{analyze_audio, analyze_iq, Analysis, AnalyzeOptions, ChannelResult};
use crate::callsign::call_occurrences;
use crate::decode::TimedChar;
use crate::detect::Spectrogram;
use crate::quality::{ConfirmConfig, CopyLedger, MasterList};
use crate::spot::Spot;

/// How long a slice is, in seconds.
pub const SLICE_SEC: f64 = 45.0;
/// How much of it the slice before has too.
pub const OVERLAP_SEC: f64 = 10.0;
/// Channels this close in two slices are the same station.
const SAME_STATION_HZ: f32 = 30.0;
/// A slice's first and last seconds can hold half a character, so the seam
/// stays clear of them.
const EDGE_SEC: f32 = 1.0;
/// Two readings of one character are stamped within this of each other.
const AGREE_SEC: f32 = 0.25;
/// Columns kept of the picture. A longer one is folded in two.
const MAX_COLUMNS: usize = 900;

/// Where each slice starts. They share `overlap` frames, and the last one is
/// moved back to full length: a few seconds of slow sending are too little to
/// read on their own.
#[must_use]
pub fn slice_starts(frames: usize, length: usize, overlap: usize) -> Vec<usize> {
    if frames == 0 {
        return Vec::new();
    }
    let step = length.saturating_sub(overlap).max(1);
    let (mut starts, mut at) = (vec![0], 0);
    while at + length < frames {
        at = (at + step).min(frames - length);
        starts.push(at);
    }
    starts
}

/// Copy a recording of any length, receiver audio or I and Q, and count the
/// calls in it with `ledger`. The recording ends at `end_secs`. The spots are what
/// the ledger made of them, and beside the copy are those it published on the
/// way.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn copy_recording(
    i: &[f32],
    q: Option<&[f32]>,
    sample_rate: u32,
    opts: &AnalyzeOptions,
    ledger: &mut CopyLedger,
    end_secs: u64,
    master: &MasterList,
    confirm: &ConfirmConfig,
) -> (Analysis, Vec<Spot>) {
    let rate = f64::from(sample_rate.max(1));
    let length = (SLICE_SEC * rate) as usize;
    let seconds = |frame: usize| (frame as f64 / rate) as f32;
    let mut copy = SliceCopy::default();
    let mut all: Option<Analysis> = None;
    let mut published = Vec::new();
    let mut heard: Vec<Spot> = Vec::new();
    let mut done = 0;
    let mut starts = slice_starts(i.len(), length, (OVERLAP_SEC * rate) as usize);
    if starts.is_empty() {
        starts.push(0);
    }
    for from in starts {
        let to = (from + length).min(i.len());
        let mut slice = match q {
            Some(q) => analyze_iq(&i[from..to], &q[from..to], sample_rate, opts),
            None => analyze_audio(&i[from..to], sample_rate, opts),
        };
        slice.channels = copy.add(slice.channels, seconds(from), seconds(to));
        let at_secs = end_secs.saturating_sub(((i.len() - to) as f64 / rate) as u64);
        let fresh = copy.fresh(std::mem::take(&mut slice.spots));
        let judged = ledger.observe(&fresh, at_secs, master, confirm);
        published.extend(judged.publish);
        // The ledger forgets a call after a while. The recording does not.
        let same = |a: &Spot, b: &Spot| {
            a.callsign == b.callsign
                && (a.frequency_khz - b.frequency_khz).abs() <= confirm.tolerance_khz
        };
        heard.retain(|old| old.confirmed && !judged.spots.iter().any(|new| same(old, new)));
        heard.extend(judged.spots);
        if let Some(before) = all {
            let mut picture = before.spectrogram;
            append_picture(&mut picture, &slice.spectrogram, done - from);
            slice.spectrogram = picture;
        }
        all = Some(slice);
        done = to;
    }
    let mut all = all.expect("there is a slice");
    for spot in &mut heard {
        spot.stale = false;
    }
    heard.sort_by(|a, b| a.frequency_hz.total_cmp(&b.frequency_hz));
    all.spots = heard;
    all.channels
        .sort_by(|a, b| a.frequency_hz.total_cmp(&b.frequency_hz));
    (all, published)
}

/// Add the columns of a slice whose first `shared` frames are in `all`.
fn append_picture(all: &mut Spectrogram, slice: &Spectrogram, shared: usize) {
    let bins = slice.bins;
    if bins == 0 || bins != all.bins || slice.hop == 0 {
        return;
    }
    // The picture so far may have been folded, and then so is the slice.
    let fold = (all.hop / slice.hop).max(1);
    let skip = (shared / slice.hop).min(slice.column_count) * bins;
    for group in slice.columns[skip..].chunks(fold * bins) {
        let at = all.columns.len();
        all.columns.extend_from_slice(&group[..bins]);
        for column in group[bins..].chunks_exact(bins) {
            for (old, new) in all.columns[at..].iter_mut().zip(column) {
                *old = (*old).max(*new);
            }
        }
    }
    all.column_count = all.columns.len() / bins;
    while all.column_count > MAX_COLUMNS {
        let folded: Vec<u8> = all
            .columns
            .chunks(2 * bins)
            .flat_map(|pair| {
                let (a, b) = pair.split_at(bins);
                let b = if b.is_empty() { a } else { b };
                a.iter().zip(b).map(|(x, y)| *x.max(y))
            })
            .collect();
        all.columns = folded;
        all.column_count = all.columns.len() / bins;
        all.hop *= 2;
    }
}

struct Station {
    channel: ChannelResult,
    /// The slice it was last heard in.
    slice: usize,
    /// The copy before that slice was added, and what the slice added to it.
    before: String,
    added: String,
}

/// The copy so far, one slice after another.
#[derive(Default)]
pub struct SliceCopy {
    stations: Vec<Station>,
    slice: usize,
    end: f32,
}

impl SliceCopy {
    /// Add a slice from `start_sec` to `end_sec` of the recording. Its
    /// characters are timed from its own start. Gives all stations so far.
    pub fn add(
        &mut self,
        channels: Vec<ChannelResult>,
        start_sec: f32,
        end_sec: f32,
    ) -> Vec<ChannelResult> {
        self.slice += 1;
        let (from, to) = (start_sec + EDGE_SEC, self.end - EDGE_SEC);
        // The closest pairs first, so that of two stations side by side
        // neither takes the other's copy.
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (n, ch) in channels.iter().enumerate() {
            for (k, station) in self.stations.iter().enumerate() {
                let apart = (station.channel.frequency_hz - ch.frequency_hz).abs();
                if apart < SAME_STATION_HZ {
                    pairs.push((apart, n, k));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut own: Vec<Option<usize>> = vec![None; channels.len()];
        for (_, n, k) in pairs {
            if own[n].is_none() && !own.contains(&Some(k)) {
                own[n] = Some(k);
            }
        }
        for (mut channel, known) in channels.into_iter().zip(own) {
            for timed in &mut channel.chars {
                timed.time_sec += start_sec;
            }
            let Some(station) = known.map(|k| &mut self.stations[k]) else {
                trim(&mut channel.chars);
                let text = if channel.chars.is_empty() {
                    channel.text.trim().to_string()
                } else {
                    joined(&channel.chars)
                };
                if !text.is_empty() {
                    channel.text.clone_from(&text);
                    self.stations.push(Station {
                        channel,
                        slice: self.slice,
                        before: String::new(),
                        added: text,
                    });
                }
                continue;
            };
            let all = &mut station.channel;
            station.before.clone_from(&all.text);
            station.added = join(all, channel.chars, from, to);
            station.slice = self.slice;
            all.frequency_hz = channel.frequency_hz;
            if channel.wpm > 0.0 {
                all.wpm = channel.wpm;
            }
            all.snr_db = all.snr_db.max(channel.snr_db);
            for call in channel.callsigns {
                if !all.callsigns.contains(&call) {
                    all.callsigns.push(call);
                }
            }
        }
        self.end = end_sec;
        let numbered = self.stations.iter().enumerate();
        numbered
            .map(|(k, station)| ChannelResult {
                id: k as u32 + 1,
                ..station.channel.clone()
            })
            .collect()
    }

    /// The last slice's spots, without sendings the slice before already
    /// counted: a call in the seconds two slices share was sent once.
    #[must_use]
    pub fn fresh(&self, mut spots: Vec<Spot>) -> Vec<Spot> {
        spots.retain_mut(|spot| {
            let apart = |s: &Station| (s.channel.frequency_hz - spot.frequency_hz).abs();
            let heard = self.stations.iter().filter(|s| s.slice == self.slice);
            let Some(station) = heard
                .filter(|s| apart(s) < SAME_STATION_HZ && !s.before.is_empty())
                .min_by(|a, b| apart(a).total_cmp(&apart(b)))
            else {
                return true;
            };
            let had = call_occurrences(&station.before, &spot.callsign);
            if had > 0 && call_occurrences(&station.channel.text, &spot.callsign) <= had {
                return false;
            }
            spot.text.clone_from(&station.added);
            true
        });
        spots
    }
}

/// Put `later` after the copy of `known`, whose last seconds it may hold
/// again from `from` to `to`. Gives what it added.
fn join(known: &mut ChannelResult, mut later: Vec<TimedChar>, from: f32, to: f32) -> String {
    let mut word = true;
    if to > from {
        let cut = seam(&known.chars, &later, from, to);
        known.chars.retain(|c| c.time_sec < cut.0);
        later.retain(|c| c.time_sec >= cut.0);
        word = cut.1;
    }
    trim(&mut known.chars);
    trim(&mut later);
    let added = joined(&later);
    if let (true, Some(first), false) = (word, later.first(), known.chars.is_empty()) {
        known.chars.push(TimedChar {
            ch: ' ',
            time_sec: first.time_sec,
        });
    }
    known.chars.extend(later);
    known.text = joined(&known.chars);
    added
}

/// Where to cut two copies of `from` to `to`: the time, and whether a word
/// ends there.
fn seam(before: &[TimedChar], after: &[TimedChar], from: f32, to: f32) -> (f32, bool) {
    let letter = |c: &&TimedChar| !c.ch.is_whitespace();
    // Where only one copy heard anything, keep all of that one.
    if !before.iter().filter(letter).any(|c| c.time_sec >= from) {
        return (from - EDGE_SEC, true);
    }
    if !after.iter().filter(letter).any(|c| c.time_sec <= to) {
        return (to + EDGE_SEC, true);
    }
    let middle = f32::midpoint(from, to);
    let starts = |chars: &[TimedChar], k: usize| k == 0 || chars[k - 1].ch.is_whitespace();
    // Cut just ahead of a character both copies have, so neither loses it.
    let mut best: Option<(f32, f32, bool)> = None;
    for (k, mark) in after.iter().enumerate() {
        if mark.ch.is_whitespace() || !(from..=to).contains(&mark.time_sec) {
            continue;
        }
        let twin = before
            .iter()
            .position(|c| c.ch == mark.ch && (c.time_sec - mark.time_sec).abs() <= AGREE_SEC);
        let Some(twin) = twin else { continue };
        let word = starts(after, k) && starts(before, twin);
        // Any word gap in reach beats a cut inside a word.
        let cost = (mark.time_sec - middle).abs() + if word { 0.0 } else { to - from };
        if best.is_none_or(|b| cost < b.0) {
            let at = mark.time_sec.min(before[twin].time_sec) - 0.01;
            best = Some((cost, at, word));
        }
    }
    // The copies may agree on nothing here.
    best.map_or((middle, true), |(_, at, word)| (at, word))
}

fn trim(chars: &mut Vec<TimedChar>) {
    while chars.last().is_some_and(|c| c.ch.is_whitespace()) {
        chars.pop();
    }
    let blanks = chars.iter().take_while(|c| c.ch.is_whitespace()).count();
    chars.drain(..blanks);
}

fn joined(chars: &[TimedChar]) -> String {
    chars.iter().map(|c| c.ch).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{render_audio, Station};

    fn timed(text: &str, start: f32, step: f32) -> Vec<TimedChar> {
        let at = |(k, ch)| TimedChar {
            ch,
            time_sec: start + k as f32 * step,
        };
        text.chars().enumerate().map(at).collect()
    }

    fn channel(chars: Vec<TimedChar>, frequency_hz: f32) -> ChannelResult {
        ChannelResult {
            id: 1,
            frequency_hz,
            wpm: 22.0,
            snr_db: 10.0,
            text: joined(&chars),
            chars,
            callsigns: Vec::new(),
        }
    }

    #[test]
    fn slices_share_the_overlap_and_the_last_one_is_full_length() {
        assert_eq!(slice_starts(50, 90, 12), [0]);
        assert_eq!(slice_starts(90, 90, 12), [0]);
        assert_eq!(slice_starts(100, 90, 12), [0, 10]);
        assert_eq!(slice_starts(200, 90, 12), [0, 78, 110]);
        assert!(slice_starts(0, 90, 12).is_empty());
    }

    #[test]
    fn a_sending_cut_into_slices_reads_as_it_was_sent() {
        let text = "THE RIVER STATION SENT A LONG REPORT ABOUT THE WEATHER AND ANTENNAWIRE ";
        let text = text.repeat(8).trim().to_string();
        for step in [0.25, 0.5, 1.2, 2.4] {
            let all = timed(&text, 0.0, step);
            let mut copy = SliceCopy::default();
            let mut out = Vec::new();
            for from in slice_starts((text.len() as f32 * step).ceil() as usize, 45, 10) {
                let (from, to) = (from as f32, from as f32 + 45.0);
                let mut heard: Vec<TimedChar> = all
                    .iter()
                    .filter(|c| (from..to).contains(&c.time_sec))
                    .map(|c| TimedChar {
                        ch: c.ch,
                        time_sec: c.time_sec - from,
                    })
                    .collect();
                // The cut leaves half of the first character.
                if from > 0.0 && heard[0].ch != ' ' {
                    heard[0].ch = 'E';
                }
                out = copy.add(vec![channel(heard, 900.0)], from, to);
            }
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].text, text, "step {step}");
        }
    }

    #[test]
    fn two_stations_side_by_side_keep_their_own_copy() {
        let mut copy = SliceCopy::default();
        let first = vec![
            channel(timed("CQ DE K1ABC", 0.0, 0.5), 900.0),
            channel(timed("TEST K1AMXT", 1.0, 0.5), 925.0),
        ];
        copy.add(first, 0.0, 45.0);
        let second = vec![
            channel(timed("K1AMXT", 20.0, 0.5), 920.0),
            channel(timed("K1ABC", 20.0, 0.5), 903.0),
        ];
        let out = copy.add(second, 35.0, 80.0);
        let texts: Vec<&str> = out.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["CQ DE K1ABC K1ABC", "TEST K1AMXT K1AMXT"]);
    }

    #[test]
    fn a_long_recording_keeps_a_station_that_was_there_for_seconds() {
        let text = "THE RIVER STATION SENT A LONG REPORT ABOUT THE WEATHER. ".repeat(3);
        let text = text.trim();
        let long = Station::new(text, 700.0, 20.0, 12.0);
        let mut short = Station::new("CQ CQ DE K1AMXT K1AMXT K", 1_500.0, 25.0, 9.0);
        short.start_sec = 52.0;
        let audio = render_audio(&[long, short], 8_000, 110.0, 0.05, 5);
        let (read, _) = copy_recording(
            &audio,
            None,
            8_000,
            &AnalyzeOptions::default(),
            &mut CopyLedger::default(),
            1_000_000,
            &MasterList::default(),
            &ConfirmConfig::default(),
        );
        let near = |hz: f32| {
            let mut all = read.channels.iter();
            all.find(|c| (c.frequency_hz - hz).abs() < 5.0)
                .map_or("", |c| c.text.as_str())
        };
        assert_eq!(near(700.0), text);
        assert!(near(1_500.0).contains("K1AMXT K1AMXT"), "{}", near(1_500.0));
        let confirmed: Vec<&str> = read
            .spots
            .iter()
            .filter(|s| s.confirmed)
            .map(|s| s.callsign.as_str())
            .collect();
        assert_eq!(confirmed, ["K1AMXT"]);
        // The picture covers the whole recording.
        let picture = &read.spectrogram;
        let shown = (picture.column_count * picture.hop) as f32 / 8_000.0;
        assert!((shown - 110.0).abs() < 2.0, "{shown}");
    }
}
