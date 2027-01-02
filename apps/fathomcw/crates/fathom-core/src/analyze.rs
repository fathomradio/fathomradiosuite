//! Batch analysis of a whole buffer: spectrum, one decoder per carrier, spots.

use crate::beneath::{beneath, Beneath, CENTRE_HZ};
use crate::callsign::{base_call, extract_sending_calls, is_one_by_one, is_plausible_callsign};
use crate::cancel::cancel_carrier;
use crate::decode::{
    decode_envelope_at, join_stretched_words, letter_seconds, levenshtein, DecodedStream,
    SpeedRange, TimedChar,
};
use crate::detect::{
    detect_signals, rides_on_others, spectrogram, stft_iq, stft_real, Keyed, Spectrogram, Stft,
};
use crate::envelope::{
    quadrature_envelope_iq, quadrature_envelope_iq_null, quadrature_envelope_null,
    quadrature_envelope_with,
};
use crate::letters::{letter_read_iq, letter_read_real, LetterRead};
use crate::morse::UNKNOWN;
use crate::spot::{utc_hhmm, Spot};
use crate::tune::{BandSource, Tune};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct AnalyzeOptions {
    pub dial_khz: f64,
    /// 1.0 is the normal detector. Higher opens more channels.
    pub sensitivity: f32,
    pub max_channels: usize,
    pub spotter: String,
    /// Override the `HHMM` stamped on spots. `None` uses current UTC.
    pub time_utc: Option<String>,
    /// Pitch, sideband, and how the dial number is interpreted.
    pub tune: Tune,
    /// Callsigns the timing search should prefer. Empty means no list is loaded.
    #[cfg_attr(feature = "serde", serde(default))]
    pub prior: Vec<String>,
    /// Only decode carriers at or above this detector frequency (audio Hz, or
    /// IQ offset). 0 with `band_high_hz` 0 means no limit.
    #[cfg_attr(feature = "serde", serde(default))]
    pub band_low_hz: f32,
    /// Only decode carriers at or below this frequency. 0 means no upper limit.
    #[cfg_attr(feature = "serde", serde(default))]
    pub band_high_hz: f32,
    /// Speeds already measured for carriers heard before. A carrier near one
    /// of these is read near that speed rather than from scratch.
    #[cfg_attr(feature = "serde", serde(default))]
    pub held_speeds: Vec<HeldSpeed>,
    /// Detector frequencies not to read this pass: carriers the squelch
    /// hid on an earlier pass. A carrier within [`SKIP_MATCH_HZ`] of one is
    /// left out before channels are counted against `max_channels`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub skip_hz: Vec<f32>,
    /// Where a weaker station was read beneath another a moment ago. It need
    /// not sign its call again to be read there.
    #[cfg_attr(feature = "serde", serde(default))]
    pub kept_hz: Vec<f32>,
}

/// A carrier this close to a frequency in [`AnalyzeOptions::skip_hz`] is
/// that carrier.
pub const SKIP_MATCH_HZ: f32 = 20.0;

/// A carrier's speed carried over from earlier windows.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct HeldSpeed {
    /// Detector frequency (audio Hz, or I/Q offset).
    pub freq_hz: f32,
    pub wpm: f32,
}

/// How far a held speed lets a read stray either way. A fade stretches or
/// shrinks single elements, not the whole fist, so the fit stays close.
pub const HOLD_SPREAD: f32 = 0.15;
/// A held speed belongs to a carrier this close.
const HOLD_MATCH_HZ: f32 = 20.0;

impl AnalyzeOptions {
    /// Whether a detected carrier falls inside the user's decode band. For I/Q
    /// the band is a distance from the centre, so stations below the centre
    /// (negative offsets) are kept the same as those above it.
    #[must_use]
    pub fn in_band(&self, freq_hz: f32) -> bool {
        let distance = freq_hz.abs();
        distance >= self.band_low_hz && (self.band_high_hz <= 0.0 || distance <= self.band_high_hz)
    }

    /// Speeds a read at `freq_hz` may use: near a held speed, else any.
    #[must_use]
    pub fn speed_at(&self, freq_hz: f32) -> SpeedRange {
        self.held_speeds
            .iter()
            .filter(|held| (held.freq_hz - freq_hz).abs() <= HOLD_MATCH_HZ)
            .min_by(|a, b| {
                (a.freq_hz - freq_hz)
                    .abs()
                    .total_cmp(&(b.freq_hz - freq_hz).abs())
            })
            .map_or(SpeedRange::ANY, |held| {
                SpeedRange::around(held.wpm, HOLD_SPREAD)
            })
    }

    /// Whether a carrier at `freq_hz` is read this pass: inside the decode
    /// band and not one the squelch is holding back.
    #[must_use]
    pub fn reads(&self, freq_hz: f32) -> bool {
        self.in_band(freq_hz)
            && !self
                .skip_hz
                .iter()
                .any(|skip| (skip - freq_hz).abs() <= SKIP_MATCH_HZ)
    }
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        Self {
            dial_khz: 7_000.0,
            sensitivity: 1.0,
            max_channels: 24,
            spotter: "N0CALL".into(),
            time_utc: None,
            tune: Tune::cw_audio(),
            prior: Vec::new(),
            band_low_hz: 0.0,
            band_high_hz: 0.0,
            held_speeds: Vec::new(),
            skip_hz: Vec::new(),
            kept_hz: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct ChannelResult {
    pub id: u32,
    pub frequency_hz: f32,
    pub wpm: f32,
    pub snr_db: f32,
    pub text: String,
    pub chars: Vec<TimedChar>,
    pub callsigns: Vec<String>,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Analysis {
    pub sample_rate: u32,
    pub dial_khz: f64,
    pub spectrogram: Spectrogram,
    pub channels: Vec<ChannelResult>,
    pub spots: Vec<Spot>,
}

/// Analyze real receiver audio (sound card, WAV, or a demodulated SSB/CW slice).
#[must_use]
pub fn analyze_audio(samples: &[f32], sample_rate: u32, opts: &AnalyzeOptions) -> Analysis {
    let stft = stft_real(samples, sample_rate);
    let spec = spectrogram(&stft);
    let mut dets = detect_signals(&stft, opts.sensitivity);
    dets.retain(|det| opts.reads(det.frequency_hz));
    dets.truncate(opts.max_channels);
    let cleaned = without_splatter(samples, sample_rate, &stft, &mut dets, opts);
    let carriers = Carriers::measure(&stft, &dets);
    let reads = each_carrier(dets.len(), |idx| {
        let det = &dets[idx];
        let beside_loud = cleaned.as_ref().filter(|c| c.covers(det.frequency_hz));
        let look = carriers.look(idx);
        let audio = beside_loud.map_or(samples, |c| &c.audio[..]);
        let speed = opts.speed_at(det.frequency_hz);
        let mut read = best_real(
            audio,
            sample_rate,
            det.frequency_hz,
            look,
            &opts.prior,
            speed,
        );
        let (env, rate) = look.envelope_real(audio, sample_rate, det.frequency_hz, WORD_LEVEL_HZ);
        leave_out_noise(&mut read.0, &env, rate);
        (read, look.sharp || beside_loud.is_some())
    });
    let mut channels = Vec::new();
    let mut levels = Vec::new();
    for ((idx, det), ((decoded, disputed), near_loud)) in dets.into_iter().enumerate().zip(reads) {
        if near_loud && click_train(&decoded.text) {
            continue;
        }
        if let Some(mut channel) =
            accept_channel(idx as u32 + 1, det.frequency_hz, decoded, opts.sensitivity)
        {
            if disputed {
                channel.callsigns.clear();
            }
            channels.push(channel);
            levels.push(carriers.level_db(idx));
        }
    }
    drop_echoes_with(&mut channels, Some(&levels));
    look_beneath(&mut channels, &carriers, opts, |freq, wpm| {
        beneath(
            samples.len(),
            |n| (2.0 * f64::from(samples[n]), 0.0),
            sample_rate,
            freq,
            wpm,
        )
    });
    channels.sort_by(|a, b| a.frequency_hz.total_cmp(&b.frequency_hz));
    let spots = spots_from(&channels, opts);
    Analysis {
        sample_rate,
        dial_khz: opts.dial_khz,
        spectrogram: spec,
        channels,
        spots,
    }
}

/// Analyze complex baseband IQ. `freq_hz` of each carrier is the offset from center.
#[must_use]
pub fn analyze_iq(i: &[f32], q: &[f32], sample_rate: u32, opts: &AnalyzeOptions) -> Analysis {
    let mut opts = opts.clone();
    opts.tune.source = BandSource::Iq;
    let opts = &opts;
    let stft = stft_iq(i, q, sample_rate);
    let spec = spectrogram(&stft);
    let mut dets = detect_signals(&stft, opts.sensitivity);
    dets.retain(|det| opts.reads(det.frequency_hz));
    dets.truncate(opts.max_channels);
    let carriers = Carriers::measure(&stft, &dets);
    let reads = each_carrier(dets.len(), |idx| {
        let det = &dets[idx];
        let look = carriers.look(idx);
        let speed = opts.speed_at(det.frequency_hz);
        let mut read = best_iq(
            i,
            q,
            sample_rate,
            det.frequency_hz,
            look,
            &opts.prior,
            speed,
        );
        let (env, rate) = look.envelope_iq(i, q, sample_rate, det.frequency_hz, WORD_LEVEL_HZ);
        leave_out_noise(&mut read.0, &env, rate);
        (read, look.sharp)
    });
    let mut channels = Vec::new();
    let mut levels = Vec::new();
    for ((idx, det), ((decoded, disputed), sharp)) in dets.into_iter().enumerate().zip(reads) {
        if sharp && click_train(&decoded.text) {
            continue;
        }
        if let Some(mut channel) =
            accept_channel(idx as u32 + 1, det.frequency_hz, decoded, opts.sensitivity)
        {
            if disputed {
                channel.callsigns.clear();
            }
            channels.push(channel);
            levels.push(carriers.level_db(idx));
        }
    }
    drop_echoes_with(&mut channels, Some(&levels));
    look_beneath(&mut channels, &carriers, opts, |freq, wpm| {
        beneath(
            i.len().min(q.len()),
            |n| (f64::from(i[n]), f64::from(q[n])),
            sample_rate,
            freq,
            wpm,
        )
    });
    channels.sort_by(|a, b| a.frequency_hz.total_cmp(&b.frequency_hz));
    let spots = spots_from(&channels, opts);
    Analysis {
        sample_rate,
        dial_khz: opts.dial_khz,
        spectrogram: spec,
        channels,
        spots,
    }
}

/// A station must be this many times over the noise on the spectrum before
/// another is looked for beneath it. It cannot be taken away well otherwise.
const BENEATH_OVER_NOISE: f32 = 12.0;
/// Two carriers this close are one station, unless each signs its own call.
const SAME_PLACE_HZ: f32 = 6.0;
/// And this close, two with the same call are.
const SAME_CALL_HZ: f32 = 100.0;

/// Take each clear station away and read what is left within 70 Hz of it: a
/// weaker one that no filter parts from it. It is only believed when it
/// signs a call of its own that two looks agree on.
fn look_beneath(
    channels: &mut Vec<ChannelResult>,
    carriers: &Carriers,
    opts: &AnalyzeOptions,
    left_at: impl Fn(f32, f32) -> Option<Beneath> + Sync + Send,
) {
    let clear: Vec<usize> = (0..channels.len())
        .filter(|&k| {
            carriers
                .level_at(channels[k].frequency_hz)
                .is_some_and(|l| l > BENEATH_OVER_NOISE * carriers.noise)
        })
        .collect();
    let look = Look {
        lift: 1.0,
        sharp: false,
        null: None,
    };
    let found = each_carrier(clear.len(), |n| {
        let over = &channels[clear[n]];
        let left = left_at(over.frequency_hz, over.wpm)?;
        let read = |audio: &[f32], off: f32| {
            let freq = left.tone_hz + off;
            let speed = opts.speed_at(freq);
            let at = CENTRE_HZ + off;
            let (read, disputed) = best_real(audio, left.rate, at, look, &opts.prior, speed);
            let mut channel = accept_channel(0, freq, read, opts.sensitivity)?;
            if disputed {
                channel.callsigns.clear();
            }
            Some(channel)
        };
        let audio = left.left();
        left.peaks.iter().take(2).find_map(|&off| {
            if !opts.reads(left.tone_hz + off) {
                return None;
            }
            let kept = opts
                .kept_hz
                .iter()
                .any(|k| (k - left.tone_hz - off).abs() < SAME_PLACE_HZ);
            let own = |c: &ChannelResult| {
                let signs = !c.callsigns.is_empty() && signs_own_call(over, c);
                (signs || kept) && !keyed_in_step(over, c)
            };
            let mut under = read(&audio, off).filter(own)?;
            let mut first = None;
            if let Some((one, two)) = left.apart(off, under.wpm) {
                first =
                    read(&one, 0.0).filter(|c| !c.callsigns.is_empty() && signs_better(c, over));
                if let Some(again) = read(&two, off).filter(own) {
                    // It knows more about the first, so it wins a tie.
                    if !signs_better(&under, &again) {
                        under = again;
                    }
                }
            }
            Some((clear[n], first, under))
        })
    });
    for (over, first, mut under) in found.into_iter().flatten() {
        if let Some(mut first) = first {
            first.id = channels[over].id;
            first.frequency_hz = channels[over].frequency_hz;
            channels[over] = first;
        }
        let apart = |c: &ChannelResult| (c.frequency_hz - under.frequency_hz).abs();
        let calls_within = |c: &ChannelResult, letters: usize| {
            c.callsigns.iter().any(|a| {
                let mut own = under.callsigns.iter();
                own.any(|b| levenshtein(a, b) <= letters)
            })
        };
        // The detector may have found it too, and read it worse. Calls that
        // are only alike are one station only at one place.
        let same_call = |c: &ChannelResult| apart(c) < SAME_CALL_HZ && calls_within(c, 0);
        let same_place = |c: &ChannelResult| {
            apart(c) < SAME_PLACE_HZ && (c.callsigns.is_empty() || calls_within(c, 2))
        };
        let twin = channels
            .iter()
            .position(same_call)
            .or_else(|| channels.iter().position(same_place));
        if let Some(k) = twin {
            if signs_better(&under, &channels[k]) {
                under.id = channels[k].id;
                channels[k] = under;
            }
        } else if channels.len() < opts.max_channels {
            under.id = channels.iter().map(|c| c.id).max().unwrap_or(0) + 1;
            channels.push(under);
        }
    }
}

/// `a` is the same station as `b`, or `b` signed nothing, and `a` has its
/// call more often.
fn signs_better(a: &ChannelResult, b: &ChannelResult) -> bool {
    let most = |c: &ChannelResult| {
        c.callsigns
            .iter()
            .map(|call| c.text.split_whitespace().filter(|w| w == call).count())
            .max()
            .unwrap_or(0)
    };
    let alike = b.callsigns.is_empty()
        || a.callsigns
            .iter()
            .any(|x| b.callsigns.iter().any(|y| levenshtein(x, y) <= 2));
    alike && most(a) > most(b)
}

/// `read(0..count)`, in order. Each carrier's read is independent of the
/// others, so they run on the decoder's worker threads.
fn each_carrier<T, F>(count: usize, read: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync + Send,
{
    crate::workers::each(count, read)
}

fn best_real(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    look: Look,
    prior: &[String],
    speed: SpeedRange,
) -> (DecodedStream, bool) {
    // Narrow when the carrier is near the noise, wider when the dit is short.
    // A second pass at the bandwidth the speed implies is the matched filter.
    const WIDTHS: [f32; 5] = [32.0, 45.0, 70.0, 120.0, 200.0];
    let mut reads: Vec<(i32, DecodedStream)> = Vec::new();
    if (150.0..=sample_rate as f32 * 0.48).contains(&freq_hz) {
        reads = crate::workers::each(WIDTHS.len(), |k| {
            let (env, rate) = look.envelope_real(samples, sample_rate, freq_hz, WIDTHS[k]);
            let env = look.lifted(env);
            let mut decoded = decode_envelope_at(&env, rate, 1.25, speed);
            apply_prior(&mut decoded, prior);
            let score = text_score(&decoded, prior);
            (score, decoded)
        });
    }
    let best = reads.iter().max_by_key(|(score, _)| *score);
    if let Some((_, found)) = best {
        let known = extract_sending_calls(&found.text)
            .iter()
            .any(|call| is_plausible_callsign(call));
        if !known && (8.0..60.0).contains(&found.wpm) {
            let matched = (found.wpm * 3.1).clamp(28.0, 200.0);
            let (env, rate) = look.envelope_real(samples, sample_rate, freq_hz, matched);
            let env = look.lifted(env);
            let mut decoded = decode_envelope_at(&env, rate, 1.25, speed);
            apply_prior(&mut decoded, prior);
            let score = text_score(&decoded, prior);
            reads.push((score, decoded));
        }
    }
    let level = envelope_level(&reads);
    let agreed = has_agreed_call(&reads);
    if !agreed {
        back_repeats(&mut reads);
    }
    let mut read = letter_read_real(
        samples,
        sample_rate,
        freq_hz,
        speed,
        agreed || settled(&reads),
    );
    if let Some(read) = &mut read {
        apply_prior(&mut read.decoded, prior);
    }
    let widths = if reads.len() < WIDTHS.len() {
        &[][..]
    } else {
        &WIDTHS[..]
    };
    pick_backed(reads, widths, read, prior, level)
}

/// Audio with the loudest carriers taken out, and which ones.
struct Cleaned {
    audio: Vec<f32>,
    gone: Vec<f32>,
}

impl Cleaned {
    fn covers(&self, freq: f32) -> bool {
        beside(&self.gone, freq)
    }
}

/// A carrier beside one taken out, not one of them, is read from the
/// cleaned audio.
fn beside(gone: &[f32], freq: f32) -> bool {
    let near = gone.iter().any(|g| (g - freq).abs() <= SPLATTER_REACH_HZ);
    let itself = gone.iter().any(|g| (g - freq).abs() < SPLATTER_SELF_HZ);
    near && !itself
}

/// A carrier this far over the noise in 500 Hz, in dB, is taken out before
/// the stations beside it are read: keyed hard, its splatter covers a weak
/// one 150 Hz away from about here up. Stations under it are left alone,
/// since taking one out costs a pass over the whole recording.
const SPLATTER_OVER_NOISE_DB: f32 = 16.0;

/// [`SPLATTER_OVER_NOISE_DB`] as a ratio of a carrier's spectrum level to
/// the spectrum's noise floor. A bin's noise grows with its width and a
/// tone's peak with the frame length, so the same station stands a different
/// height over the floor at each sample rate: at 8 kHz about 17 dB more than
/// its SNR in 500 Hz, at 192 kHz (wider bins) about 13 dB.
fn splatter_over_noise(stft: &Stft) -> f32 {
    let half_band = stft.sample_rate as f32 / 2.0;
    let per_bin = 10.0 * (stft.fft_size as f32 * 500.0 / half_band).log10() + SPECTRUM_OFFSET_DB;
    10f32.powf((SPLATTER_OVER_NOISE_DB + per_bin) / 20.0)
}

/// How much less a carrier stands over the floor than the frame's gain
/// implies: the Hann window, keying, and the floor being a low quantile.
/// Measured at 8, 48 and 192 kHz.
const SPECTRUM_OFFSET_DB: f32 = -4.0;
/// How far from it a carrier is read from the cleaned audio, in hertz. Hard
/// keying splatters across the whole passband.
const SPLATTER_REACH_HZ: f32 = 3_000.0;
/// A carrier found once the splatter is gone must stand this far over the
/// noise (in magnitude, 20 dB).
const SPLATTER_FOUND_OVER_NOISE: f32 = 10.0;
/// A carrier found before must still stand this far (in magnitude, 6 dB)
/// over what bare noise measures as a carrier once the splatter is gone.
const SPLATTER_KEPT_OVER_IDLE: f32 = 2.0;
/// Bare noise is measured as a carrier this often across the band, in hertz.
const IDLE_STEP_HZ: f32 = 23.0;
/// A carrier this close to one this many times stronger (in magnitude) is
/// its keying sideband.
const SIDEBAND_HZ: f32 = 25.0;
const SIDEBAND_WEAKER: f32 = 3.0;
/// What the subtraction leaves of a carrier's keying shows up within this
/// many hertz of it: no new carrier is looked for there.
const SPLATTER_NEW_FROM_HZ: f32 = 60.0;
/// What is left of it in the cleaned audio sits this close, in hertz.
const SPLATTER_SELF_HZ: f32 = 30.0;

/// A loud carrier at least this fraction of another's size (10 dB) is nulled
/// while that one is taken out.
const LOUD_RIVAL: f32 = 0.316;

/// Scratch memory the speculative take-outs may hold at once. Each try
/// keeps a few phasors as long as the audio, so trying one per worker on a
/// busy band doubled the listener's resident memory during a rescan.
const TAKEOUT_SCRATCH_BYTES: usize = 20 << 20;

/// How many take-outs to try at once: one per worker, as far as
/// [`TAKEOUT_SCRATCH_BYTES`] allows, and at least one. Two for 12 s of
/// 8 kHz audio, one at 48 kHz. Which tries run together does not change the
/// result, only how much is worked out ahead.
fn takeout_batch(samples: usize, sample_rate: u32) -> usize {
    let blocks = samples / crate::cancel::phasor_step(sample_rate);
    // Five phasors of two f64 each at the peak, and the cleaned copy.
    let per_try = blocks * 16 * 5 + samples * 4;
    (TAKEOUT_SCRATCH_BYTES / per_try.max(1)).clamp(1, crate::workers::threads().max(1))
}

/// Take the loudest keyed carriers out of the audio and look again for
/// carriers beside them: their splatter hid weak stations from the
/// detector as well as from the decoder, and showed up as carriers of its
/// own. `dets` loses those and gains the ones it hid.
fn without_splatter(
    samples: &[f32],
    sample_rate: u32,
    stft: &Stft,
    dets: &mut Vec<crate::detect::Detection>,
    opts: &AnalyzeOptions,
) -> Option<Cleaned> {
    let whole = stft;
    let carriers = Carriers::measure(stft, dets);
    let over = splatter_over_noise(stft);
    let loud: Vec<(f32, f32)> = carriers
        .levels
        .iter()
        .copied()
        .filter(|&(_, l)| carriers.noise > 0.0 && l > over * carriers.noise)
        .collect();
    // Each loud carrier is tried plain, then with its loud rivals nulled,
    // and each try that works changes the audio the next carrier is taken
    // from. The tries are pure functions of that audio, so the next few are
    // run at once on the worker threads, and their results are taken in the
    // same order a single thread would try them. Tries after the first one
    // that works are dropped: they read the audio from before it.
    let tries: Vec<(usize, Vec<f32>)> = loud
        .iter()
        .enumerate()
        .flat_map(|(k, &(f, level))| {
            // Only a neighbour about as loud spoils this one's take-out: one
            // 10 dB down comes through the look 25 dB under it, and every
            // null costs a pass over the whole phasor. Nulls are tried only
            // when the plain take-out fails.
            let rivals: Vec<f32> = loud
                .iter()
                .filter(|&&(g, l)| g != f && l >= LOUD_RIVAL * level)
                .map(|&(g, _)| g)
                .collect();
            let plain = std::iter::once((k, Vec::new()));
            let nulled = (!rivals.is_empty()).then_some((k, rivals));
            plain.chain(nulled)
        })
        .collect();
    let mut audio: Option<Vec<f32>> = None;
    let mut gone = Vec::new();
    let batch = takeout_batch(samples.len(), sample_rate);
    let mut next = 0;
    while next < tries.len() {
        let from = audio.as_deref().unwrap_or(samples);
        let ahead = &tries[next..(next + batch).min(tries.len())];
        let results = crate::workers::each(ahead.len(), |j| {
            let (k, rivals) = &ahead[j];
            cancel_carrier(from, sample_rate, loud[*k].0, rivals)
        });
        let mut taken = None;
        for (j, result) in results.into_iter().enumerate() {
            if let Some(cleaned) = result {
                taken = Some((j, cleaned));
                break;
            }
        }
        match taken {
            Some((j, cleaned)) => {
                let k = ahead[j].0;
                audio = Some(cleaned);
                gone.push(loud[k].0);
                // The carrier's other try, if any, is skipped too.
                next += j + 1;
                while next < tries.len() && tries[next].0 == k {
                    next += 1;
                }
            }
            None => next += ahead.len(),
        }
    }
    let audio = audio?;
    // Carriers are looked for again with the clicks blanked, but read from
    // the audio as it is: the blanks would cut into their marks.
    let edges = key_edges(samples, sample_rate, &gone);
    let stft = match blank_clicks(&audio, sample_rate, &edges) {
        Some(blanked) => stft_real(&blanked, sample_rate),
        None => stft_real(&audio, sample_rate),
    };
    let all = detect_signals(&stft, opts.sensitivity);
    let near = |f: f32, list: &[crate::detect::Detection]| {
        list.iter()
            .any(|d| (d.frequency_hz - f).abs() < SPLATTER_SELF_HZ / 2.0)
    };
    // A carrier found in the first pass that is gone now, or barely over the
    // noise, was the splatter itself. One just beside a far stronger one is
    // that one's keying sideband; with the splatter removed it would only
    // read junk, so it is dropped.
    let left = Carriers::measure(&stft, dets);
    let idle = idle_level(&stft, &gone, opts);
    let sideband = |f: f32, level: f32| {
        left.levels.iter().any(|&(g, l)| {
            (g - f).abs() < SIDEBAND_HZ && (g - f).abs() > 1.0 && l > SIDEBAND_WEAKER * level
        })
    };
    let keep: Vec<bool> = left
        .levels
        .iter()
        .map(|&(f, level)| {
            let stands = level > SPLATTER_KEPT_OVER_IDLE * idle;
            !beside(&gone, f) || (near(f, &all) && stands && !sideband(f, level))
        })
        .collect();
    let mut k = 0;
    dets.retain(|_| {
        k += 1;
        keep[k - 1]
    });
    // Only a clear carrier joins: what the splatter hid is a station well
    // over the noise, while what a click train leaves behind is spread thin.
    let again: Vec<crate::detect::Detection> = all
        .into_iter()
        .filter(|det| {
            let f = det.frequency_hz;
            let by_gone = gone.iter().any(|g| (g - f).abs() < SPLATTER_NEW_FROM_HZ);
            opts.reads(f) && beside(&gone, f) && !by_gone && !near(f, dets)
        })
        .collect();
    let found = Carriers::measure(&stft, &again);
    for (k, det) in again.into_iter().enumerate() {
        let clear = found.levels[k].1 > SPLATTER_FOUND_OVER_NOISE * found.noise;
        if clear && dets.len() < opts.max_channels {
            dets.push(det);
        }
    }
    // What is left may still be made by the carriers taken out: clicks that
    // no subtraction fits, and what an overloaded receiver adds.
    let loud: Vec<Keyed> = gone.iter().map(|g| Keyed::at(whole, *g)).collect();
    dets.retain(|det| {
        let f = det.frequency_hz;
        !beside(&gone, f) || !rides_on_others(&stft, f, &loud)
    });
    Some(Cleaned { audio, gone })
}

/// What a carrier's keyed level reads where there is no carrier: the loud
/// end of the noise in a few bins. Measured on a grid across the band
/// beside the carriers taken out; most of it is bare noise, so the median
/// is.
fn idle_level(stft: &Stft, gone: &[f32], opts: &AnalyzeOptions) -> f32 {
    let (Some(lo), Some(hi)) = (
        gone.iter().copied().reduce(f32::min),
        gone.iter().copied().reduce(f32::max),
    ) else {
        return 0.0;
    };
    let mut grid = Vec::new();
    let mut f = lo - SPLATTER_REACH_HZ;
    while f <= hi + SPLATTER_REACH_HZ {
        if opts.in_band(f)
            && beside(gone, f)
            && !gone.iter().any(|g| (g - f).abs() < SPLATTER_NEW_FROM_HZ)
        {
            grid.push(crate::detect::Detection {
                frequency_hz: f,
                score: 0.0,
            });
        }
        f += IDLE_STEP_HZ;
    }
    let mut levels: Vec<f32> = Carriers::measure(stft, &grid)
        .levels
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    if levels.is_empty() {
        return 0.0;
    }
    let mid = levels.len() / 2;
    levels.select_nth_unstable_by(mid, f32::total_cmp);
    levels[mid]
}

/// Each carrier's keyed level from the spectrogram, and the band's noise.
///
/// The decoder's thresholds were tuned with the loudest carrier near full
/// scale. A weak station beside a loud one sits 30 dB or more below that and
/// busted under them, so a clear carrier is lifted to the loudest one's level.
/// Noise is not: the same thresholds are what keep a bare noise channel quiet.
struct Carriers {
    /// Frequency and keyed level per detection.
    levels: Vec<(f32, f32)>,
    noise: f32,
    top: f32,
}

impl Carriers {
    fn measure(stft: &Stft, dets: &[crate::detect::Detection]) -> Self {
        let width = stft.frames.first().map_or(0, Vec::len) as i64;
        let levels: Vec<(f32, f32)> = dets
            .iter()
            .map(|det| {
                let bin = (det.frequency_hz / stft.bin_hz).round() as i64;
                let mut peaks: Vec<f32> = stft
                    .frames
                    .iter()
                    .map(|frame| {
                        (bin - 1..=bin + 1)
                            .map(|b| {
                                if stft.complex {
                                    b.rem_euclid(width.max(1))
                                } else {
                                    b
                                }
                            })
                            .filter(|b| (0..width).contains(b))
                            .map(|b| frame[b as usize])
                            .fold(0.0f32, f32::max)
                    })
                    .collect();
                if peaks.is_empty() {
                    return (det.frequency_hz, 0.0);
                }
                // The loud end of its frames, so key-up gaps do not pull it down.
                let at = (peaks.len() * 9 / 10).min(peaks.len() - 1);
                peaks.select_nth_unstable_by(at, f32::total_cmp);
                (det.frequency_hz, peaks[at])
            })
            .collect();
        // The noise between a loud station's elements: while it is keyed down
        // its keying spreads into every bin and the floor reads far too high.
        let step = (stft.frames.len() / 48).max(1);
        let mut floors: Vec<f32> = stft
            .frames
            .iter()
            .step_by(step)
            .map(|frame| crate::detect::noise_floor(frame.clone()))
            .collect();
        let noise = if floors.is_empty() {
            0.0
        } else {
            let at = floors.len() / 5;
            floors.select_nth_unstable_by(at, f32::total_cmp);
            floors[at]
        };
        let top = levels.iter().map(|l| l.1).fold(0.0f32, f32::max);
        Self { levels, noise, top }
    }

    /// The keyed level of the carrier found at `freq`.
    fn level_at(&self, freq: f32) -> Option<f32> {
        self.levels.iter().find(|l| l.0 == freq).map(|l| l.1)
    }

    /// A carrier's keyed level on the spectrum, in dB.
    fn level_db(&self, me: usize) -> f32 {
        20.0 * self.levels[me].1.max(1e-9).log10()
    }

    /// How to look at one carrier: lifted to the loudest one's level when it
    /// is clearly a carrier, and through the sharp filter when a carrier at
    /// least 12 dB louder sits within 1.2 kHz.
    fn look(&self, me: usize) -> Look {
        const CLEAR_CARRIER: f32 = 4.0;
        const LOUD_NEIGHBOUR: f32 = 4.0;
        let (freq, level) = self.levels[me];
        let sharp = self
            .levels
            .iter()
            .any(|&(f, l)| (f - freq).abs() < 1_200.0 && l > LOUD_NEIGHBOUR * level);
        let lift = if level <= 0.0 || level < CLEAR_CARRIER * self.noise {
            1.0
        } else {
            (self.top / level).max(1.0)
        };
        // The loudest such carrier close by: its sidelobes are what a weak
        // station there is buried under, so the averages null it exactly.
        let null = self
            .levels
            .iter()
            .filter(|&&(f, l)| {
                let df = (f - freq).abs();
                (NULL_FROM_HZ..NULL_TO_HZ).contains(&df) && l > LOUD_NEIGHBOUR * level
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|&(f, _)| f - freq);
        Look { lift, sharp, null }
    }
}

/// A loud carrier's key clicks, read beside it: every click is a short
/// burst, so the copy is a run of dit-only letters (E I S H 5) with no call
/// in it. A weak station there sends its call.
fn click_train(text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(char::is_ascii_alphanumeric).collect();
    if letters.len() < 8 {
        return false;
    }
    let dit_only = |c: &char| matches!(c, 'E' | 'I' | 'S' | 'H' | '5');
    let dits = letters.iter().filter(|c| dit_only(c)).count();
    // Clicks spell call-shaped words too (S5E, EH5S): those do not count.
    let has_call = extract_sending_calls(text)
        .iter()
        .any(|call| is_plausible_callsign(call) && !call.chars().all(|c| dit_only(&c)));
    !has_call && dits * 4 >= letters.len() * 3
}

/// Either side of a loud carrier's key edge, in milliseconds, its clicks
/// show in the envelope of a carrier anywhere in the band.
const CLICK_REACH_MS: usize = 6;

/// Where the carriers taken out key on or off, one flag a millisecond, with
/// [`CLICK_REACH_MS`] either side. A hard-keyed rig clicks there, and the
/// clicks spread across the whole passband.
fn key_edges(samples: &[f32], rate: u32, gone: &[f32]) -> Vec<bool> {
    let mut near: Vec<bool> = Vec::new();
    for &f in gone {
        let (env, _) = crate::envelope::quadrature_envelope_with(samples, rate, f, 200.0, false);
        if near.is_empty() {
            near = vec![false; env.len()];
        }
        let mut sorted = env.clone();
        let [top] = crate::decode::order_stats(&mut sorted, &[(env.len().max(1) - 1) * 95 / 100]);
        let half = 0.5 * top;
        for k in 1..env.len().min(near.len()) {
            if (env[k] > half) != (env[k - 1] > half) {
                let a = k.saturating_sub(CLICK_REACH_MS);
                let b = (k + CLICK_REACH_MS + 1).min(near.len());
                near[a..b].iter_mut().for_each(|x| *x = true);
            }
        }
    }
    near
}

/// Power at the key edges over power away from them, in the audio once the
/// loud carriers are out, past which their clicks are blanked.
const CLICKY: f64 = 4.0;

/// A hard-keyed rig's clicks are broadband bursts at its key edges, left in
/// the audio when its carrier is taken out. Louder than everything else
/// there, they stand up as carriers of their own wherever they bunch up.
/// The audio with them silenced, when they are there.
fn blank_clicks(audio: &[f32], rate: u32, edges: &[bool]) -> Option<Vec<f32>> {
    let per = crate::envelope::decimation_for(rate);
    let (mut at, mut n_at, mut away, mut n_away) = (0.0f64, 0usize, 0.0f64, 0usize);
    for (k, x) in audio.iter().enumerate() {
        let p = f64::from(*x) * f64::from(*x);
        if edges.get(k / per).copied().unwrap_or(false) {
            at += p;
            n_at += 1;
        } else {
            away += p;
            n_away += 1;
        }
    }
    if n_at == 0 || n_away == 0 || at / n_at as f64 <= CLICKY * away / n_away as f64 {
        return None;
    }
    let mut blanked = audio.to_vec();
    for (k, x) in blanked.iter_mut().enumerate() {
        if edges.get(k / per).copied().unwrap_or(false) {
            *x = 0.0;
        }
    }
    Some(blanked)
}

/// Offsets where a loud neighbour is nulled rather than only filtered.
/// Closer than this the null's averages get too long for the keying; further
/// out the sharp look already takes a 40 dB carrier down far enough.
const NULL_FROM_HZ: f32 = 60.0;
const NULL_TO_HZ: f32 = 450.0;

/// Filter that the level of each word is measured through, in hertz.
const WORD_LEVEL_HZ: f32 = 50.0;
/// What the letters of receiver noise and key clicks are made of.
const DITS_ONLY: &str = "EISH5";
/// Words of noise in a station's pauses are this much weaker than it (9 dB).
const IN_PAUSE: f32 = 0.35;
/// A word of a fading station is no more than this much weaker than one
/// beside it (4 dB).
const FADED_ALIKE: f32 = 0.63;
/// Letters with a dah that it takes to say how loud a station is.
const LETTERS_FOR_LEVEL: usize = 4;

/// Take out the words that receiver noise makes in the pauses of a station.
///
/// Noise reads as dits, so only words made of dits and lone letters are looked
/// at, and only when the station's letters with dahs say how loud it is. Such a
/// word goes when it is far weaker than those and than the longer words on both
/// sides of it. Where the last words go, a space is left: the station did
/// pause there.
fn leave_out_noise(read: &mut DecodedStream, env: &[f32], rate: f32) {
    let dits_only = |c: &TimedChar| DITS_ONLY.contains(c.ch) || c.ch == UNKNOWN;
    let words = || read.chars.split(|c| c.ch == ' ').filter(|w| !w.is_empty());
    if read.wpm < 5.0 || !words().any(|w| w.iter().all(dits_only)) {
        return;
    }
    let dit = ((1.2 / read.wpm * rate) as usize).max(1);
    let mut sum = vec![0.0f64; env.len() + 1];
    for (k, v) in env.iter().enumerate() {
        sum[k + 1] = sum[k] + f64::from(*v);
    }
    // The loudest dit of a character, which is stamped at its end.
    let level = |c: &TimedChar| {
        let end = ((c.time_sec * rate) as usize + dit / 2).min(env.len());
        let length = (letter_seconds(c.ch, read.wpm) * rate) as usize + dit / 2;
        let from = end.saturating_sub(length);
        (from + dit..=end)
            .map(|k| ((sum[k] - sum[k - dit]) / dit as f64) as f32)
            .fold(0.0f32, f32::max)
    };
    let mut keyed: Vec<f32> = read
        .chars
        .iter()
        .filter(|c| c.ch != ' ' && !dits_only(c))
        .map(level)
        .collect();
    if keyed.len() < LETTERS_FOR_LEVEL {
        return;
    }
    keyed.sort_unstable_by(f32::total_cmp);
    let station = keyed[keyed.len() / 2];
    // Each word, its level, and whether it is made of dits.
    let words: Vec<(&[TimedChar], f32, bool)> = words()
        .map(|w| {
            let loudest = w.iter().map(level).fold(0.0f32, f32::max);
            let lone = w.len() == 1 && w[0].ch != 'K';
            (w, loudest, lone || w.iter().all(dits_only))
        })
        .collect();
    let noise = |k: usize| {
        let (_, own, dits) = words[k];
        let beside = |w: Option<&(&[TimedChar], f32, bool)>| {
            w.is_some_and(|(_, level, _)| own >= level * FADED_ALIKE)
        };
        let sent = |w: &&(&[TimedChar], f32, bool)| !w.2 && w.0.len() > 2;
        dits && own < station * IN_PAUSE
            && !beside(words[..k].iter().rev().find(sent))
            && !beside(words[k + 1..].iter().find(sent))
    };
    let mut kept: Vec<TimedChar> = Vec::with_capacity(read.chars.len());
    for (k, (word, _, _)) in words.iter().enumerate() {
        let gap = word[0].time_sec;
        if kept.last().is_some_and(|c| c.ch != ' ') {
            kept.push(TimedChar {
                ch: ' ',
                time_sec: gap,
            });
        }
        if !noise(k) {
            kept.extend_from_slice(word);
        }
    }
    read.chars = kept;
    read.text = read.chars.iter().map(|c| c.ch).collect();
}

#[derive(Clone, Copy)]
struct Look {
    lift: f32,
    sharp: bool,
    /// Offset of a loud carrier to null, in hertz.
    null: Option<f32>,
}

impl Look {
    fn envelope_real(self, samples: &[f32], rate: u32, freq: f32, bw: f32) -> (Vec<f32>, f32) {
        match self.null {
            Some(df) => quadrature_envelope_null(samples, rate, freq, bw, df),
            None => quadrature_envelope_with(samples, rate, freq, bw, self.sharp),
        }
    }

    fn envelope_iq(self, i: &[f32], q: &[f32], rate: u32, freq: f32, bw: f32) -> (Vec<f32>, f32) {
        match self.null {
            Some(df) => quadrature_envelope_iq_null(i, q, rate, freq, bw, df),
            None => quadrature_envelope_iq(i, q, rate, freq, bw, self.sharp),
        }
    }

    fn lifted(self, mut env: Vec<f32>) -> Vec<f32> {
        if self.lift != 1.0 {
            for v in &mut env {
                *v *= self.lift;
            }
        }
        env
    }
}

/// No call has been copied by two looks yet: the carrier is near the
/// noise (a lone look still finds call-shaped noise there), where the letter
/// reader is worth its cost.
/// With no two looks agreeing, a look that spelled the same call twice
/// agrees with itself: two sendings, the way two looks agree. Noise does not
/// repeat a whole call.
fn repeat_bonus(text: &str) -> i32 {
    let words: Vec<&str> = text.split_whitespace().collect();
    let twice = words
        .iter()
        .enumerate()
        .any(|(k, w)| is_plausible_callsign(w) && words[k + 1..].contains(w));
    if twice {
        AGREE_BONUS
    } else {
        0
    }
}

/// The letter reader writes a call it read from several sendings at once
/// into its text only once, so the text alone no longer shows the repeat.
fn letter_bonus(text: &str, combined: bool) -> i32 {
    if combined {
        AGREE_BONUS
    } else {
        repeat_bonus(text)
    }
}

/// While no two looks agree on a call, one that spelled it twice counts.
fn back_repeats(reads: &mut [(i32, DecodedStream)]) {
    for (score, d) in reads {
        *score += repeat_bonus(&d.text);
    }
}

/// A fade breaks the looks that slice an envelope in the same places, so they
/// agree with each other and still miss letters. The letter reader follows
/// it, and on a fading signal its copy stands above theirs.
const FADING_TRUST: i32 = 200;

/// The signal's level as the best of the other looks measures it. The letter
/// reader's own figure is some 12 dB lower, so a station's level would jump,
/// and with it the squelch, whenever its copy is chosen.
fn envelope_level(reads: &[(i32, DecodedStream)]) -> Option<f32> {
    let (_, best) = reads.iter().max_by_key(|(score, _)| *score)?;
    Some(best.snr_db)
}

/// A phase that holds this well from mark to mark is a carrier's. What is read
/// in noise stays under about 0.4.
const CARRIER_PHASE: f64 = 0.5;
/// Share of the letter reader's copy that another look must have read at the
/// same moments, where the phase does not tell. Looks at noise share next to
/// nothing, because each filter width makes its own marks out of it.
const SHARED_COPY: f32 = 0.15;
/// Two filters, one at least twice as wide as the other, that share this much
/// have read one sender, whatever the letter reader made of it.
const SHARED_ACROSS_WIDTHS: f32 = 0.6;
/// Dits and dahs in the shared letters, at least. Two looks at noise now and
/// then agree on an E or two.
const SHARED_ELEMENTS: f32 = 12.0;

/// How much of two copies is the same letters at the same moments: the share,
/// from 0 to 1, with each letter counted by its dits and dahs, and how many of
/// those the shared letters have.
fn shared_copy(a: &DecodedStream, b: &DecodedStream) -> (f32, f32) {
    const SLACK_SEC: f32 = 0.08;
    let letters = |d: &DecodedStream| -> Vec<(char, f32, f32)> {
        d.chars
            .iter()
            .filter(|c| c.ch.is_ascii_alphanumeric())
            .map(|c| {
                let elements = crate::morse::keying(&c.ch.to_string()).len();
                (c.ch, c.time_sec, elements as f32)
            })
            .collect()
    };
    let (a, b) = (letters(a), letters(b));
    let all: f32 = a.iter().chain(&b).map(|l| l.2).sum();
    if all <= 0.0 {
        return (0.0, 0.0);
    }
    let found = |these: &[(char, f32, f32)], those: &[(char, f32, f32)]| -> f32 {
        these
            .iter()
            .filter(|l| {
                those
                    .iter()
                    .any(|o| o.0 == l.0 && (o.1 - l.1).abs() <= SLACK_SEC)
            })
            .map(|l| l.2)
            .sum()
    };
    let shared = found(&a, &b) + found(&b, &a);
    (shared / all, shared / 2.0)
}

/// Whether the letter reader read a sender: the carrier's phase holds, or
/// another look read some of the same letters at the same moments. Receiver
/// noise swells and sinks like a fading signal, and the letter reader is sure
/// of what it finds there.
fn letters_backed(read: &LetterRead, reads: &[(i32, DecodedStream)]) -> bool {
    read.agreement >= CARRIER_PHASE
        || reads
            .iter()
            .any(|(_, other)| shared_copy(&read.decoded, other).0 >= SHARED_COPY)
}

/// Whether two of the looks, taken through filters of clearly different
/// `widths`, read the same keying.
fn widths_agree(reads: &[(i32, DecodedStream)], widths: &[f32]) -> bool {
    widths.iter().enumerate().any(|(j, narrow)| {
        widths.iter().enumerate().any(|(k, wide)| {
            if *wide < 2.0 * narrow {
                return false;
            }
            let (share, elements) = shared_copy(&reads[j].1, &reads[k].1);
            share >= SHARED_ACROSS_WIDTHS && elements >= SHARED_ELEMENTS
        })
    })
}

/// Chooses among the looks at one carrier and the letter reader's, as
/// [`pick_read`] does. When nothing says that they are more than receiver
/// noise, the choice is empty, or not to be spotted if one of them has a call.
fn pick_backed(
    mut reads: Vec<(i32, DecodedStream)>,
    widths: &[f32],
    read: Option<LetterRead>,
    prior: &[String],
    level: Option<f32>,
) -> (DecodedStream, bool) {
    let Some(read) = read else {
        return pick_read(reads);
    };
    if letters_backed(&read, &reads) {
        reads.push(letter_look(read, prior, level));
        return pick_read(reads);
    }
    let agreed = widths_agree(&reads, widths);
    let signed = reads.iter().any(|(_, d)| {
        extract_sending_calls(&d.text)
            .iter()
            .any(|call| call_is_sent(&d.text, call))
    });
    if !agreed && !signed {
        reads.clear();
    }
    let (chosen, disputed) = pick_read(reads);
    (chosen, disputed || !agreed)
}

/// The letter reader's copy as another look at the keying.
fn letter_look(read: LetterRead, prior: &[String], level: Option<f32>) -> (i32, DecodedStream) {
    let mut decoded = read.decoded;
    let trust = if read.fades || read.held {
        FADING_TRUST
    } else {
        0
    };
    let score = text_score(&decoded, prior) + letter_bonus(&decoded.text, read.combined) + trust;
    decoded.snr_db = level.unwrap_or(decoded.snr_db);
    (score, decoded)
}

/// Most of the looks are sure of one and the same copy, spaces included. The
/// letter reader holds the gaps to three and seven dits, so on a steady
/// signal it could only make the words worse.
fn settled(reads: &[(i32, DecodedStream)]) -> bool {
    const LEAST_LETTERS: usize = 6;
    const SURE: f32 = 0.85;
    reads.iter().any(|(_, a)| {
        let same = reads.iter().filter(|(_, b)| a.text == b.text).count();
        same * 2 > reads.len()
            && a.confidence >= SURE
            && !a.text.contains(UNKNOWN)
            && a.text.chars().filter(|c| !c.is_whitespace()).count() >= LEAST_LETTERS
    })
}

fn has_agreed_call(reads: &[(i32, DecodedStream)]) -> bool {
    let calls: Vec<Vec<String>> = reads
        .iter()
        .map(|(_, d)| {
            extract_sending_calls(&d.text)
                .into_iter()
                .filter(|call| is_plausible_callsign(call))
                .collect()
        })
        .collect();
    calls.iter().enumerate().any(|(k, cs)| {
        cs.iter()
            .any(|call| calls.iter().skip(k + 1).any(|other| other.contains(call)))
    })
}

/// Each bandwidth is another look at the same keying. When one read's call
/// is copied by more of the looks than another's, it is more likely right,
/// so agreement adds to a read's score.
const AGREE_BONUS: i32 = 40;

/// Looks whose whole copy matches another look's are reading the same
/// keying the same way. Free text (a ragchew) has no call to agree on, and
/// a look that turns noise into a call-shaped word must not outrank the
/// looks that agree letter for letter. Used only when no call is agreed.
const TEXT_AGREE_BONUS: i32 = 60;

/// Copies this close (edit distance over length, spaces ignored) agree.
const TEXT_AGREE_DISTANCE: f32 = 0.2;

/// How many other looks copied nearly the same text as look number k.
fn text_votes(reads: &[(i32, DecodedStream)], k: usize) -> i32 {
    let squash = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let mine = squash(&reads[k].1.text);
    if mine.chars().count() < 6 {
        return 0;
    }
    reads
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != k)
        .filter(|(_, (_, d))| {
            let other = squash(&d.text);
            let len = mine.chars().count().max(other.chars().count()) as f32;
            (levenshtein(&mine, &other) as f32) <= TEXT_AGREE_DISTANCE * len
        })
        .count() as i32
}

/// Points per unit of confidence when another look, sharing the call,
/// copied the whole over letter for letter. Far less than `AGREE_BONUS`:
/// it breaks near-ties between looks that read the call alike and never
/// outvotes the call itself. Only the most confident such look counts,
/// because neighbouring bandwidths often make the same mistakes, and a
/// row of them must not bury a better-scored look. Near copies earn
/// nothing, so a look a little off each of the others cannot collect
/// agreement from all sides.
const TEXT_TIE_BONUS: f32 = 10.0;

/// The highest confidence among the other looks, of those `include` picks,
/// whose copy is exactly look number k's (spaces ignored). 0 if none.
fn same_copy_confidence(
    reads: &[(i32, DecodedStream)],
    k: usize,
    include: impl Fn(usize) -> bool,
) -> f32 {
    let squash = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let mine = squash(&reads[k].1.text);
    if mine.chars().count() < 6 {
        return 0.0;
    }
    reads
        .iter()
        .enumerate()
        .filter(|(j, (_, d))| *j != k && include(*j) && squash(&d.text) == mine)
        .map(|(_, (_, d))| d.confidence.clamp(0.0, 1.0))
        .fold(0.0, f32::max)
}

/// The chosen read, and whether the looks disagreed on the call: the winner's
/// call came from that one look alone while another look copied a different
/// call. A call like that is a guess, so it is shown but not spotted.
fn pick_read(reads: Vec<(i32, DecodedStream)>) -> (DecodedStream, bool) {
    // A one-by-one call (`K7X`) is what a fade leaves of the tail of a
    // longer call, and the looks that lose the same letters agree on it.
    // It earns no agreement.
    let calls: Vec<Vec<String>> = reads
        .iter()
        .map(|(_, d)| {
            extract_sending_calls(&d.text)
                .into_iter()
                .filter(|call| is_plausible_callsign(call) && !is_one_by_one(call))
                .collect()
        })
        .collect();
    let votes = |call: &String| calls.iter().filter(|cs| cs.contains(call)).count() as i32;
    // Whole-text agreement decides only when no call is agreed on; when
    // one is, the call vote above already says which looks read it right.
    // It backs only looks that spell no call: free text that several looks
    // copy alike beats a lone call-shaped word made of noise, but looks a
    // fade broke the same way must not outvote the look that read the call.
    let by_text = !has_agreed_call(&reads);
    let squashed: Vec<String> = reads
        .iter()
        .map(|(_, d)| d.text.chars().filter(|c| !c.is_whitespace()).collect())
        .collect();
    let confirmed_elsewhere = |k: usize| {
        calls
            .iter()
            .enumerate()
            .any(|(j, cs)| squashed[j] != squashed[k] && cs.iter().any(|c| calls[k].contains(c)))
    };
    let mut best: Option<(i32, usize)> = None;
    for (k, (score, _)) in reads.iter().enumerate() {
        let agree = calls[k].iter().map(votes).max().unwrap_or(1).max(1) - 1;
        let text_agree = if by_text && calls[k].is_empty() {
            TEXT_AGREE_BONUS * text_votes(&reads, k)
        } else {
            0
        };
        // Among looks that share an agreed call, the copy other looks
        // spell letter for letter is likelier right in its other words too.
        // The call must also be read by a look that copied the rest
        // differently: identical copies already vote for their call once,
        // and must not earn a second bonus for agreeing with themselves.
        let tie = if !by_text && agree > 0 && confirmed_elsewhere(k) {
            let shares_call = |j: usize| calls[j].iter().any(|c| calls[k].contains(c));
            (TEXT_TIE_BONUS * same_copy_confidence(&reads, k, shares_call)).round() as i32
        } else {
            0
        };
        let total = score
            .saturating_add(AGREE_BONUS * agree)
            .saturating_add(text_agree)
            .saturating_add(tie);
        if best.is_none_or(|(b, _)| total > b) {
            best = Some((total, k));
        }
    }
    match best {
        Some((_, k)) => {
            // A call the read itself spells in two sendings, and another
            // read spells too, if not after a DE, is backed: noise rarely
            // spells one call three times over.
            let text = &reads[k].1.text;
            let twice = |call: &String| {
                let mine = text.split_whitespace().filter(|w| *w == call).count();
                mine >= 2
                    && mine > spelled_other_ways(text, call)
                    && (mine >= 3
                        || reads.iter().enumerate().any(|(j, (_, d))| {
                            j != k && d.text.split_whitespace().any(|w| near_in_word(w, call))
                        }))
            };
            let alone =
                !calls[k].is_empty() && calls[k].iter().all(|call| votes(call) < 2 && !twice(call));
            let rival = calls
                .iter()
                .enumerate()
                .any(|(j, cs)| j != k && cs.iter().any(|call| !calls[k].contains(call)));
            let mut read = reads.into_iter().nth(k).map(|(_, d)| d).unwrap();
            join_stretched_words(&mut read);
            (read, alone && rival)
        }
        None => (
            DecodedStream {
                text: String::new(),
                wpm: 0.0,
                snr_db: 0.0,
                confidence: 0.0,
                chars: Vec::new(),
            },
            false,
        ),
    }
}

fn best_iq(
    i: &[f32],
    q: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    look: Look,
    prior: &[String],
    speed: SpeedRange,
) -> (DecodedStream, bool) {
    const WIDTHS: [f32; 3] = [40.0, 80.0, 150.0];
    let mut reads: Vec<(i32, DecodedStream)> = crate::workers::each(WIDTHS.len(), |k| {
        let (env, rate) = look.envelope_iq(i, q, sample_rate, freq_hz, WIDTHS[k]);
        let env = look.lifted(env);
        let decoded = decode_envelope_at(&env, rate, 1.25, speed);
        let score = text_score(&decoded, prior);
        (score, decoded)
    });
    let level = envelope_level(&reads);
    let agreed = has_agreed_call(&reads);
    if !agreed {
        back_repeats(&mut reads);
    }
    let read = letter_read_iq(i, q, sample_rate, freq_hz, speed, agreed || settled(&reads));
    pick_backed(reads, &WIDTHS, read, prior, level)
}

fn text_score(d: &DecodedStream, prior: &[String]) -> i32 {
    let good = d.text.chars().filter(|c| c.is_ascii_alphanumeric()).count() as i32;
    let bad = d.text.chars().filter(|c| *c == UNKNOWN).count() as i32;
    if good == 0 {
        return i32::MIN / 4;
    }
    let calls = extract_sending_calls(&d.text);
    let plausible = calls.iter().any(|call| is_plausible_callsign(call));
    // One bonus for a real call, so a long string of noise cannot outrank a
    // narrow filter that still has "DE" in it.
    let call_bonus = if plausible { 100 } else { 0 };
    let prior_bonus = if calls
        .iter()
        .any(|call| prior.iter().any(|known| known.eq_ignore_ascii_case(call)))
    {
        60
    } else {
        0
    };
    let words = d.text.split_whitespace();
    let mut word_bonus = 0;
    for word in words {
        if word == "DE" {
            word_bonus += 36;
        } else if word == "CQ" || word == "TEST" {
            word_bonus += 14;
        } else if word == "K" || word == "599" {
            word_bonus += 8;
        } else if word.chars().all(|c| c.is_ascii_digit()) {
            word_bonus += 2;
        }
    }
    // Once a real call is on the page, more correctly copied text wins. A
    // string of noise with no call does not get that reward.
    let useful = if plausible { good } else { good.min(24) };
    let mut score =
        (d.confidence * 40.0) as i32 + useful - bad * 12 + call_bonus + prior_bonus + word_bonus;
    score += d.snr_db.clamp(0.0, 18.0) as i32;
    if (8.0..=60.0).contains(&d.wpm) {
        score += 8;
    }
    score
}

/// Rewrite a one-character miss when the call list contains exactly one repair.
fn apply_prior(stream: &mut DecodedStream, prior: &[String]) {
    if prior.is_empty() || stream.chars.is_empty() {
        return;
    }
    let mut word = String::new();
    let mut idxs = Vec::new();
    let mut fixes: Vec<(Vec<usize>, String)> = Vec::new();
    for (i, timed) in stream.chars.iter().enumerate() {
        if timed.ch == ' ' {
            if let Some(fixed) = prior_repair(&word, prior) {
                fixes.push((idxs.clone(), fixed));
            }
            word.clear();
            idxs.clear();
        } else {
            word.push(timed.ch);
            idxs.push(i);
        }
    }
    if let Some(fixed) = prior_repair(&word, prior) {
        fixes.push((idxs, fixed));
    }
    for (idxs, fixed) in fixes {
        if idxs.len() != fixed.len() {
            continue;
        }
        for (i, ch) in idxs.into_iter().zip(fixed.chars()) {
            stream.chars[i].ch = ch;
        }
    }
    stream.text = stream.chars.iter().map(|timed| timed.ch).collect();
}

fn prior_repair(token: &str, prior: &[String]) -> Option<String> {
    if token.len() < 4 || !token.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut hit: Option<&str> = None;
    for known in prior {
        if known.len() != token.len() {
            continue;
        }
        if known.eq_ignore_ascii_case(token) {
            return None;
        }
        if crate::decode::levenshtein(known, token) == 1 {
            if hit.is_some() {
                return None;
            }
            hit = Some(known);
        }
    }
    hit.map(|call| call.to_ascii_uppercase())
}

fn call_is_sent(text: &str, call: &str) -> bool {
    if !is_plausible_callsign(call) {
        return false;
    }
    let tokens: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '/')
        .filter(|token| !token.is_empty())
        .collect();
    let is_call = |token: &str| base_call(token).eq_ignore_ascii_case(base_call(call));
    let opener = |token: &str| {
        let word = token.to_ascii_uppercase();
        // A CQ whose tail broke up still opens a CQ (`CQEC`, `CQQ`).
        matches!(word.as_str(), "DE" | "CQ" | "TEST")
            || (word.starts_with("CQ")
                && word.len() <= 4
                && word.chars().all(|ch| ch.is_ascii_alphabetic()))
    };
    // A bare call, even repeated, is a caller in someone's pileup and is not
    // spotted. A call after CQ, DE, or TEST is the station signing.
    tokens
        .windows(2)
        .any(|pair| opener(pair[0]) && is_call(pair[1]))
        || tokens.windows(3).any(|three| {
            // The word between the opener and the call was broken: `CQ 6
            // W1AMXY` (the gap inside DE lost), `CQ MT W1AMXY`, or the first of a
            // doubled call with a misplaced gap (`TEST KOILR K8AXLR`).
            let middle = three[1].to_ascii_uppercase();
            let slip = middle.len() >= 4
                && (levenshtein(&middle, &call.to_ascii_uppercase()) == 1
                    || same_keying_with_dahs(&middle, call));
            let after_cq = three[0].to_ascii_uppercase().starts_with("CQ");
            opener(three[0]) && ((after_cq && three[1].len() <= 2) || slip) && is_call(three[2])
        })
        || behind_a_faded_copy(&tokens, call)
}

/// `CQ DE WEELAW W1AMXY`: a fade broke the first copy of the call, the second
/// came through. Between `DE` and the call there are one to four words
/// that together key about as many elements as the call itself, which is
/// what a broken copy of it looks like. A word of noise is far shorter or
/// far longer. Also `CQ TEE W1AMXY W1AMXY`: after a CQ, a call sent twice in a
/// row is the station signing even when DE was lost.
fn behind_a_faded_copy(tokens: &[&str], call: &str) -> bool {
    let is_call = |token: &str| base_call(token).eq_ignore_ascii_case(base_call(call));
    let elements = |text: &str| crate::morse::keying(text).len();
    let want = elements(call);
    if want == 0 {
        return false;
    }
    for (at, token) in tokens.iter().enumerate() {
        if !is_call(token) {
            continue;
        }
        let cq_before = tokens[..at]
            .iter()
            .any(|word| word.to_ascii_uppercase().starts_with("CQ"));
        if cq_before && at >= 1 && is_call(tokens[at - 1]) {
            return true;
        }
        for gap in 1..=4 {
            let Some(de) = at.checked_sub(gap + 1) else {
                break;
            };
            if !tokens[de].eq_ignore_ascii_case("DE") {
                continue;
            }
            // `DE W1AMXY TU K8AXLR`: the word after DE is the sender, and the
            // call after it someone else.
            if tokens[de + 1..at]
                .iter()
                .any(|word| is_plausible_callsign(word))
            {
                break;
            }
            let between: usize = tokens[de + 1..at].iter().map(|word| elements(word)).sum();
            if (between * 2 >= want) && (between * 10 <= want * 16) {
                return true;
            }
        }
    }
    false
}

/// Same dits and dahs with gaps moved, and enough dahs that the match means
/// something: noise copies as runs of E, I, S, H, and `DSHEE` keys exactly
/// like `B5EI`.
fn same_keying_with_dahs(word: &str, call: &str) -> bool {
    let keyed = crate::morse::keying(call);
    keyed.matches('-').count() >= 3 && crate::morse::keying(word) == keyed
}

/// A loud station's keying splatter can still be strong enough to copy. It
/// then reads back the same words as the station itself, a few hundred hertz
/// away and well down in level. Two real stations never send the same text in
/// step, so a weaker channel that copies a stronger neighbour is dropped.
#[cfg(test)]
fn drop_echoes(channels: &mut Vec<ChannelResult>) {
    drop_echoes_with(channels, None);
}

/// `levels`: each channel's carrier level in dB, measured on the spectrum.
/// The decoded SNR is an on/off contrast: a ghost seen through the sharp
/// filter can show more contrast than the loud carrier it echoes, so when the
/// carrier levels are known they decide which of two copies is the echo.
fn drop_echoes_with(channels: &mut Vec<ChannelResult>, levels: Option<&[f32]>) {
    let letters =
        |text: &str| -> String { text.chars().filter(char::is_ascii_alphanumeric).collect() };
    let loudness: Vec<f32> = match levels {
        Some(l) if l.len() == channels.len() => l.to_vec(),
        _ => channels.iter().map(|c| c.snr_db).collect(),
    };
    let mut order: Vec<usize> = (0..channels.len()).collect();
    order.sort_by(|&a, &b| loudness[b].total_cmp(&loudness[a]));
    let mut drop = vec![false; channels.len()];
    for (rank, &weak) in order.iter().enumerate() {
        let weak_text = letters(&channels[weak].text);
        // A short piece is only matched as a stop along a drifting carrier.
        let short = weak_text.len() < 8;
        for &strong in &order[..rank] {
            if drop[strong] {
                continue;
            }
            let (s, w) = (&channels[strong], &channels[weak]);
            if (s.frequency_hz - w.frequency_hz).abs() > 600.0 {
                // Far off, only a copy keyed letter for letter with a much
                // louder carrier is its image: a harmonic, a sound card image
                // or the click spectrum of a hard-keyed rig, kilohertz away.
                if !short
                    && loudness[weak] <= loudness[strong] - 6.0
                    && keyed_in_step(s, w)
                    && !signs_own_call(s, w)
                {
                    drop[weak] = true;
                    break;
                }
                continue;
            }
            if short {
                if drift_twin(s, w, &letters(&s.text), &weak_text) {
                    drop[weak] = true;
                    break;
                }
                continue;
            }
            if loudness[weak] > loudness[strong] - 6.0 {
                // As loud as the stronger one: not splatter. It can still be
                // the same drifting carrier, found again further along its
                // slide, sending the very same words.
                if drift_twin(s, w, &letters(&s.text), &weak_text) {
                    drop[weak] = true;
                    break;
                }
                continue;
            }
            // Key clicks key in step with the carrier, so a ghost copies the
            // loud station letter for letter at the same moments, even where
            // it busts the call into a different one.
            if keyed_in_step(s, w) && !signs_own_call(s, w) {
                drop[weak] = true;
                break;
            }
            // Contest CQs share most of their letters. Different calls are
            // different stations, however alike the rest reads.
            let calls_differ = !s.callsigns.is_empty()
                && !w.callsigns.is_empty()
                && !w.callsigns.iter().any(|call| s.callsigns.contains(call));
            if calls_differ {
                continue;
            }
            let strong_text = letters(&s.text);
            let longest = strong_text.len().max(weak_text.len()).max(1);
            let distance = crate::decode::levenshtein(&strong_text, &weak_text);
            if (distance as f32) <= 0.35 * longest as f32 {
                drop[weak] = true;
                break;
            }
        }
    }
    let mut index = 0;
    channels.retain(|_| {
        let keep = !drop[index];
        index += 1;
        keep
    });
}

/// Stations in a pileup can send the same exchange on the same instant at
/// the same speed, so all but their calls key in step. An image copies the
/// call too, letter for letter, even where it busts a letter or two; a real
/// station signs a call of its own, whose letters the louder one is not
/// sending at those moments.
fn signs_own_call(s: &ChannelResult, w: &ChannelResult) -> bool {
    const SLACK_SEC: f32 = 0.1;
    let mut words: Vec<Vec<(char, f32)>> = vec![Vec::new()];
    for c in &w.chars {
        if c.ch.is_ascii_alphanumeric() {
            words.last_mut().unwrap().push((c.ch, c.time_sec));
        } else if !words.last().unwrap().is_empty() {
            words.push(Vec::new());
        }
    }
    words.into_iter().any(|word| {
        let text: String = word.iter().map(|(ch, _)| *ch).collect();
        if word.len() < 4 || !is_plausible_callsign(&text) || s.callsigns.contains(&text) {
            return false;
        }
        let in_step = word
            .iter()
            .filter(|(ch, t)| {
                s.chars
                    .iter()
                    .any(|c| c.ch == *ch && (c.time_sec - t).abs() <= SLACK_SEC)
            })
            .count();
        in_step * 4 <= word.len()
    })
}

/// Most of the weaker copy is the stronger one's letters at the same moments.
/// Two real stations never line up like this for more than a word.
fn keyed_in_step(s: &ChannelResult, w: &ChannelResult) -> bool {
    const SLACK_SEC: f32 = 0.1;
    let letters = |ch: &ChannelResult| -> Vec<(char, f32)> {
        ch.chars
            .iter()
            .filter(|c| c.ch.is_ascii_alphanumeric())
            .map(|c| (c.ch, c.time_sec))
            .collect()
    };
    let (mut strong, weak) = (letters(s), letters(w));
    if weak.len() < 8 {
        return false;
    }
    strong.sort_by(|a, b| a.1.total_cmp(&b.1));
    let matched = weak
        .iter()
        .filter(|(ch, t)| {
            let from = strong.partition_point(|(_, st)| *st < t - SLACK_SEC);
            strong[from..]
                .iter()
                .take_while(|(_, st)| *st <= t + SLACK_SEC)
                .any(|(sc, _)| sc == ch)
        })
        .count();
    matched >= 6 && matched as f32 >= 0.6 * weak.len() as f32
}

/// A carrier that drifts while it sends is found at several places along its
/// slide, and every one of them copies the same words. Two real stations near
/// each other do not send a long, identical text, so a close match there is
/// one station.
fn drift_twin(s: &ChannelResult, w: &ChannelResult, strong: &str, weak: &str) -> bool {
    const DRIFT_SPAN_HZ: f32 = 400.0;
    if (s.frequency_hz - w.frequency_hz).abs() > DRIFT_SPAN_HZ {
        return false;
    }
    // From the text: a channel whose looks disagreed keeps its copy but
    // not its callsigns, and it is still the same carrier.
    let s_calls = extract_sending_calls(&s.text);
    let w_calls = extract_sending_calls(&w.text);
    let shared_call = s_calls.iter().any(|call| w_calls.contains(call));
    let no_calls = s_calls.is_empty() && w_calls.is_empty();
    if !shared_call && !(no_calls && weak.len() >= 16) {
        return false;
    }
    // A narrow filter on a sliding carrier copies only the stretch of the
    // slide that passes through it, so the copies are different pieces of
    // one text. One call at one speed is still one station.
    let same_speed = (s.wpm - w.wpm).abs() <= 0.15 * s.wpm.max(w.wpm);
    if shared_call && same_speed {
        return true;
    }
    let longest = strong.len().max(weak.len()).max(1);
    weak.len() >= 10 && (levenshtein(strong, weak) as f32) <= 0.2 * longest as f32
}

/// Each signs a call of its own twice, and the calls are not alike. A
/// sideband that reads junk does not repeat a call.
fn two_stations(a: &Spot, b: &Spot) -> bool {
    let twice = |s: &Spot| {
        s.text
            .split_whitespace()
            .filter(|w| *w == s.callsign)
            .count()
            >= 2
    };
    twice(a) && twice(b) && levenshtein(&a.callsign, &b.callsign) >= 3
}

fn same_carrier(a: &Spot, b: &Spot) -> bool {
    let df = (a.frequency_hz - b.frequency_hz).abs();
    if df < 42.0 {
        return true;
    }
    if df > 220.0 {
        return false;
    }
    a.callsign == b.callsign || crate::decode::levenshtein(&a.callsign, &b.callsign) <= 1
}

pub(crate) fn accept_channel(
    id: u32,
    freq: f32,
    decoded: DecodedStream,
    sensitivity: f32,
) -> Option<ChannelResult> {
    let good = decoded
        .text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .count();
    let need = if sensitivity >= 1.4 { 2 } else { 3 };
    if good < need || decoded.wpm < 5.0 {
        return None;
    }
    // Only calls a station sends (after DE, CQ or TEST, or doubled) with
    // a prefix that exists. A call-shaped word in noise is not listed.
    let callsigns = extract_sending_calls(&decoded.text)
        .into_iter()
        .filter(|call| is_plausible_callsign(call) && call_is_sent(&decoded.text, call))
        .collect();
    Some(ChannelResult {
        id,
        frequency_hz: freq,
        wpm: decoded.wpm,
        snr_db: decoded.snr_db,
        text: decoded.text,
        chars: decoded.chars,
        callsigns,
    })
}

/// A copy that spells one call three ways (`N6AMXV TEST CQ N6AMXU N6AMXK`) busted
/// at least two of them and cannot say which one stands, so it spots none of
/// them. Two spellings once each are left to the copy ledger, which follows
/// the station over several windows.
fn outvoted_in_copy(text: &str, call: &str) -> bool {
    let mine = crate::callsign::call_occurrences(text, call) as usize;
    spelled_other_ways(text, call) > mine
}

/// `word` is `call` a letter off, or holds it so, run in with other letters
/// (`B?TDNTEKK9DNTE` for `K9DXTE`): near the noise a look often loses the
/// gap before a call.
fn near_in_word(word: &str, call: &str) -> bool {
    if word.len() + 1 >= call.len() && crate::decode::levenshtein(word, call) <= 1 {
        return true;
    }
    let (w, n) = (word.as_bytes(), call.len());
    w.len() > n
        && w.windows(n).any(|part| {
            let part = std::str::from_utf8(part).unwrap_or("");
            crate::decode::levenshtein(part, call) <= 1
        })
}

/// Words of a copy that spell `call` another way: a plausible call a letter
/// or two off it, not the call run into a K.
fn spelled_other_ways(text: &str, call: &str) -> usize {
    text.split_whitespace()
        .filter(|word| {
            base_call(word) != base_call(call)
                // `W8IXAAK` is the call run into a K, not another spelling.
                && !word.starts_with(call)
                && !call.starts_with(*word)
                && word.len().abs_diff(call.len()) <= 1
                && is_plausible_callsign(word)
                && crate::decode::levenshtein(word, call) <= 2
        })
        .count()
}

fn spots_from(channels: &[ChannelResult], opts: &AnalyzeOptions) -> Vec<Spot> {
    let time = opts.time_utc.clone().unwrap_or_else(utc_hhmm);
    let mut spots = Vec::new();
    for ch in channels {
        for call in &ch.callsigns {
            // A bare call-shaped token is how noise becomes a spot (`E5I`,
            // `TA5X`). The sender is the call after DE, CQ, or TEST.
            if !call_is_sent(&ch.text, call) || outvoted_in_copy(&ch.text, call) {
                continue;
            }
            let rf_hz = opts
                .tune
                .rf_hz(opts.dial_khz * 1000.0, f64::from(ch.frequency_hz));
            spots.push(Spot {
                callsign: call.clone(),
                frequency_khz: crate::tune::round_spot_khz(rf_hz),
                rf_hz,
                frequency_hz: ch.frequency_hz,
                wpm: ch.wpm,
                snr_db: ch.snr_db,
                time_utc: time.clone(),
                text: ch.text.clone(),
                confirmed: false,
                copies: 0,
                copies_needed: 0,
                in_master: false,
                stale: false,
                quality: crate::spot::SkimQuality::Valid,
            });
        }
    }
    // A keying sideband copies the same call, or a one-character miss of it,
    // a few tens of hertz away. A different call 50 Hz away is another station.
    spots.sort_by(|a, b| b.snr_db.total_cmp(&a.snr_db));
    let mut kept = Vec::new();
    for spot in spots {
        let echo = kept
            .iter()
            .any(|other: &Spot| same_carrier(other, &spot) && !two_stations(other, &spot));
        if !echo {
            kept.push(spot);
        }
    }
    kept.sort_by(|a, b| a.frequency_hz.total_cmp(&b.frequency_hz));
    kept
}

#[cfg(test)]
mod tests {

    /// The take-out gate is independent of the sample rate: the same station
    /// is or is not taken out at 8, 48 and 192 kHz.
    #[test]
    fn only_a_loud_carrier_is_taken_out_at_any_rate() {
        use crate::generate::{render_audio, Station};
        for rate in [8_000u32, 48_000, 192_000] {
            let in_500 = |db: f32| db - 10.0 * ((rate as f32 / 2.0) / 500.0).log10();
            let mut stations = Vec::new();
            for (k, db) in [3.0f32, 8.0, 11.0, 13.0].into_iter().enumerate() {
                let mut st = Station::new(
                    "CQ CQ DE W1AMXY W1AMXY K",
                    600.0 + 500.0 * k as f32,
                    22.0,
                    in_500(db),
                );
                st.seed = k as u64;
                stations.push(st);
            }
            let opts = AnalyzeOptions::default();
            let ordinary = render_audio(&stations, rate, 6.0, 0.02, 3);
            let stft = stft_real(&ordinary, rate);
            let mut dets = detect_signals(&stft, opts.sensitivity);
            let gone = without_splatter(&ordinary, rate, &stft, &mut dets, &opts).map(|c| c.gone);
            assert!(gone.is_none(), "{rate} Hz: took out {gone:?}");
            let mut loud = Station::new("CQ TEST K1ABC K1ABC TEST", 2_900.0, 26.0, in_500(40.0));
            loud.hard = true;
            loud.seed = 9;
            stations.push(loud);
            let with_loud = render_audio(&stations, rate, 6.0, 0.02, 3);
            let stft = stft_real(&with_loud, rate);
            let mut dets = detect_signals(&stft, opts.sensitivity);
            let gone = without_splatter(&with_loud, rate, &stft, &mut dets, &opts).map(|c| c.gone);
            let gone = gone.unwrap_or_default();
            assert!(
                gone.len() == 1 && (gone[0] - 2_900.0).abs() < 20.0,
                "{rate} Hz: took out {gone:?}"
            );
        }
    }

    fn read(text: &str) -> DecodedStream {
        DecodedStream {
            text: text.into(),
            wpm: 22.0,
            snr_db: 10.0,
            confidence: 0.8,
            chars: Vec::new(),
        }
    }

    #[test]
    fn looks_that_agree_on_the_call_outvote_one_louder_bust() {
        let reads = vec![
            (211, read("CQ DE W1AMSY K")),
            (196, read("R DE W1AMXY K")),
            (180, read("?Q DE W1AMXY K")),
            (179, read("KQ DE W1AMXY")),
        ];
        let (picked, disputed) = pick_read(reads);
        assert_eq!(picked.text, "R DE W1AMXY K");
        assert!(!disputed);
    }

    #[test]
    fn looks_that_copy_alike_break_a_tie_on_the_call() {
        // All four looks read the call. Two copy the whole over letter for
        // letter; the best-scored look, a few points ahead, loses the final
        // K to a U.
        let reads = vec![
            (197, read("CQ DE K1AMXT K1AMXT U")),
            (192, read("CQ DE K1AMXT K1AMXT K")),
            (190, read("CQDE K1AMXT K1AMXT K")),
            (185, read("CQ DE K1AMXT K1AMXR K")),
        ];
        let (picked, disputed) = pick_read(reads);
        assert_eq!(picked.text, "CQ DE K1AMXT K1AMXT K");
        assert!(!disputed);
    }

    #[test]
    fn a_copy_near_every_other_look_earns_no_tie_break() {
        // The second look is one or two letters off each of the others but
        // matches none of them. Only exact copies count, so the looks
        // that spell the over alike win.
        let reads = vec![
            (163, read("EE K1AMXD K1AMXR U")),
            (175, read("EE K1AMXT K1AMXR U")),
            (173, read("EE K1AMXT K1AMXT K")),
            (165, read("EE K1AMXT K1AMXT U")),
            (171, read("EE K1AMXT K1AMXT K")),
        ];
        let (picked, _) = pick_read(reads);
        assert_eq!(picked.text, "EE K1AMXT K1AMXT K");
    }

    #[test]
    fn a_row_of_identical_looks_does_not_bury_a_better_one() {
        // Narrow looks often share a mistake. Three that copy each other
        // exactly earn one look's tie break, not three.
        let reads = vec![
            (174, read("CMET TIE W8IXAA W8IXAA")),
            (173, read("CGT TIE W8IXAA W8IXAA")),
            (173, read("CGT TIE W8IXAA W8IXAA")),
            (173, read("CGT TIE W8IXAA W8IXAA")),
            (186, read("CQ TIE W8IXAA W8IXAA")),
        ];
        let (picked, _) = pick_read(reads);
        assert_eq!(picked.text, "CQ TIE W8IXAA W8IXAA");
    }

    #[test]
    fn copying_alike_never_outvotes_the_call() {
        // Two looks agree letter for letter on a bust call; three others
        // read the right one. The call vote still decides.
        let reads = vec![
            (205, read("CQ DE W1AMSY K")),
            (204, read("CQ DE W1AMSY K")),
            (190, read("CQ DE W1AMXY K")),
            (185, read("Q DE W1AMXY K")),
            (180, read("CQ DE W1AMXY")),
        ];
        let (picked, _) = pick_read(reads);
        assert_eq!(picked.text, "CQ DE W1AMXY K");
    }

    #[test]
    fn a_one_by_one_call_from_faded_looks_earns_no_agreement() {
        // Four looks lose the same letters in a trough and agree on `K7X`.
        // A 1x1 call earns no agreement, so the best-scored look stands.
        let reads = vec![
            (225, read("CQ DE NQTHX NK7X K")),
            (185, read("CQ T EE NQE ESQ N K7X K")),
            (185, read("CQ TEEE NQIESX N K7X K")),
            (181, read("CQ NEE NQIHX N K7X K")),
            (167, read("FQ E E NQE ESX N K7X K")),
        ];
        let (picked, _) = pick_read(reads);
        assert_eq!(picked.text, "CQ DE NQTHX NK7X K");
    }

    #[test]
    fn a_call_one_look_spells_three_times_is_backed() {
        // Near the noise the other looks lose the call or read another;
        // one look that spells it whole in three sendings, more than any
        // other way, still stands.
        let reads = vec![
            (190, read("CQ DE 9A1X 9A1X K CQ CQ DE 9A1X K")),
            (180, read("CQ DE 9A1T EE K")),
            (60, read("TT EE")),
        ];
        let (picked, disputed) = pick_read(reads);
        assert_eq!(picked.text, "CQ DE 9A1X 9A1X K CQ CQ DE 9A1X K");
        assert!(!disputed);
        // Spelled twice, and no other look near it, against a rival it
        // stays a guess.
        let reads = vec![
            (190, read("CQ DE 9A1X 9A1X K")),
            (180, read("CQ DE K1ABC EE K")),
        ];
        assert!(pick_read(reads).1);
    }

    #[test]
    fn a_call_from_one_look_against_another_is_disputed() {
        let reads = vec![
            (194, read("CZ DE NZ7X")),
            (192, read("CGE DE NB7X")),
            (58, read("NTETE TIETEE")),
        ];
        let (picked, disputed) = pick_read(reads);
        assert_eq!(picked.text, "CZ DE NZ7X");
        assert!(disputed);
        // A lone call with nothing against it stands.
        let (_, disputed) = pick_read(vec![(194, read("CQ DE NQ7X")), (58, read("EEE TT"))]);
        assert!(!disputed);
    }

    #[test]
    fn iq_stations_below_the_centre_are_in_band() {
        let all = super::AnalyzeOptions::default();
        assert!(all.in_band(-6000.0) && all.in_band(0.0) && all.in_band(2500.0));
        let narrow = super::AnalyzeOptions {
            band_low_hz: 300.0,
            band_high_hz: 3000.0,
            ..super::AnalyzeOptions::default()
        };
        assert!(narrow.in_band(-1500.0) && narrow.in_band(1500.0));
        assert!(!narrow.in_band(-6000.0) && !narrow.in_band(100.0));
    }

    use super::*;
    use crate::generate::{render_audio, Station};

    fn channel(text: &str, call: &str) -> ChannelResult {
        ChannelResult {
            id: 1,
            frequency_hz: 1200.0,
            wpm: 22.0,
            snr_db: 10.0,
            text: text.into(),
            chars: Vec::new(),
            callsigns: vec![call.into()],
        }
    }

    #[test]
    fn noise_that_looks_like_a_call_is_not_spotted() {
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            ..AnalyzeOptions::default()
        };
        let noise = channel("?IE? E EE I EH E5I E SE E", "E5I");
        let faded = channel("CGI BE NIIT4X TA5X", "TA5X");
        assert!(spots_from(&[noise, faded], &opts).is_empty());
    }

    #[test]
    fn a_channel_lists_only_calls_a_station_sends() {
        let noise = accept_channel(1, 900.0, read("E E EIT?M0E4 T E5I TEIE"), 1.0).unwrap();
        assert!(noise.callsigns.is_empty(), "{:?}", noise.callsigns);
        let unallocated = accept_channel(1, 900.0, read("CQ DE D1ADC D1ADC K"), 1.0).unwrap();
        assert!(
            unallocated.callsigns.is_empty(),
            "{:?}",
            unallocated.callsigns
        );
        let cq = accept_channel(1, 900.0, read("CQ TEST K1ABC K1ABC TEST"), 1.0).unwrap();
        assert_eq!(cq.callsigns, ["K1ABC"]);
    }

    #[test]
    fn a_call_after_de_is_spotted() {
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            ..AnalyzeOptions::default()
        };
        let spots = spots_from(&[channel("CQ DE W1AMXY K", "W1AMXY")], &opts);
        assert_eq!(spots.len(), 1);
        assert_eq!(spots[0].callsign, "W1AMXY");
    }

    /// The live decoder and every slice of a recording start and stop where
    /// they like, mostly inside a character.
    #[test]
    fn a_clear_copy_survives_a_cut_through_its_first_character() {
        let mut st = Station::new(
            "QUEEN AND SO ON. THE GAME RUNNER AND THE PLAYER PRACTICE",
            750.0,
            15.0,
            25.0,
        );
        st.start_sec = 0.0;
        let audio = render_audio(&[st], 8_000, 40.0, 0.01, 8);
        // Cuts all through the first letters.
        for cut in 1..12 {
            let from = cut * 8_000 / 5;
            let heard = &audio[from..from + 20 * 8_000];
            let read = analyze_audio(heard, 8_000, &AnalyzeOptions::default());
            let text = &read.channels[0].text;
            assert!(text.contains(" AND SO ON. THE GAM"), "cut {cut}: {text}");
        }
    }

    /// An overloaded receiver adds carriers where two loud stations mix. They
    /// sound only while both send. A weak station among them stays.
    #[test]
    fn mixing_products_of_two_loud_stations_are_not_listed() {
        let station = |text: &str, hz: f32, wpm: f32, snr: f32, seed: u64| {
            let mut st = Station::new(text, hz, wpm, snr);
            st.seed = seed;
            st
        };
        let first = "CQ CQ DE W1AMXY W1AMXY K CQ DE W1AMXY W1AMXY K";
        let second = "TEST K8AXLR K8AXLR TEST TEST K8AXLR K8AXLR TEST";
        let third = "CQ CQ DE N7AXZR N7AXZR K CQ DE N7AXZR N7AXZR K";
        let stations = [
            station(first, 900.0, 24.0, 40.0, 1),
            station(second, 1_310.0, 28.0, 38.0, 2),
            station(third, 2_200.0, 22.0, 12.0, 3),
        ];
        let mut audio = render_audio(&stations, 8_000, 20.0, 0.002, 5);
        for x in &mut audio {
            *x += 0.05 * *x * *x + 0.15 * *x * *x * *x;
        }
        let read = analyze_audio(&audio, 8_000, &AnalyzeOptions::default());
        let heard: Vec<i32> = read
            .channels
            .iter()
            .map(|c| (c.frequency_hz / 10.0).round() as i32 * 10)
            .collect();
        assert_eq!(heard, [900, 1_310, 2_200], "{:?}", read.channels);
    }

    /// Short words made of dits go when they are far below the station, and stay
    /// when the words beside them have faded as well.
    #[test]
    fn words_of_dits_go_only_when_the_station_has_not_faded() {
        let copy = |faded: f32| {
            let (rate, wpm) = (200.0f32, 24.0f32);
            let dit = 1.2 / wpm;
            let mut env: Vec<f32> = Vec::new();
            let mut chars = Vec::new();
            let hold = |env: &mut Vec<f32>, dits: f32, level: f32| {
                let n = (dits * dit * rate).round() as usize;
                env.extend(std::iter::repeat_n(level, n));
            };
            let words = [
                ("CQ", 1.0),
                ("DE", 1.0),
                ("W1AMXY", 1.0),
                ("TEST", faded),
                ("IS", 0.2),
                ("E", 0.2),
                ("TEST", faded),
                ("W1AMXY", 1.0),
            ];
            for (word, level) in words {
                hold(&mut env, 4.0, 0.02);
                if !chars.is_empty() {
                    chars.push(TimedChar {
                        ch: ' ',
                        time_sec: env.len() as f32 / rate,
                    });
                }
                for ch in word.chars() {
                    for e in crate::morse::encode_morse(&ch.to_string()).chars() {
                        hold(&mut env, if e == '-' { 3.0 } else { 1.0 }, level);
                        hold(&mut env, 1.0, 0.02);
                    }
                    chars.push(TimedChar {
                        ch,
                        time_sec: env.len() as f32 / rate - dit,
                    });
                    hold(&mut env, 2.0, 0.02);
                }
            }
            let mut read = DecodedStream {
                text: chars.iter().map(|c| c.ch).collect(),
                wpm,
                snr_db: 20.0,
                confidence: 1.0,
                chars,
            };
            leave_out_noise(&mut read, &env, rate);
            read.text
        };
        assert_eq!(copy(1.0), "CQ DE W1AMXY TEST TEST W1AMXY");
        assert_eq!(copy(0.25), "CQ DE W1AMXY TEST IS E TEST W1AMXY");
    }

    /// Receiver noise in the pauses between overs does not fill a copy with E's.
    #[test]
    fn noise_in_the_pauses_is_not_copied() {
        let mut words = Vec::new();
        for seed in 0..4 {
            let mut st = Station::new("TU W1AMXY TEST", 900.0, 30.0, 14.0);
            st.start_sec = 0.5;
            let mut later = Station::new("K8AXLR 5NN 14 TU", 900.0, 30.0, 14.0);
            later.start_sec = 11.0;
            let audio = render_audio(&[st, later], 8_000, 18.0, 0.02, 20 + seed);
            let read = analyze_audio(&audio, 8_000, &AnalyzeOptions::default());
            words.extend(read.channels.iter().map(|c| c.text.trim().to_string()));
        }
        assert_eq!(words, ["TU W1AMXY TEST K8AXLR 5NN 14 TU"; 4]);
    }

    /// A practice recording is silent between the elements, and the noise that
    /// its compression adds comes and goes with them. Its zero is a little off.
    #[test]
    fn slow_morse_in_silence_is_found() {
        for wpm in [15.0, 20.0, 25.0] {
            let mut st = Station::new("NOW THE TEXT IS HERE", 750.0, wpm, 45.0);
            st.spacing = 3.0;
            let mut audio = render_audio(&[st], 8_000, 40.0, 0.01, 8);
            let loud = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let mut last = usize::MAX / 2;
            for x in &mut audio {
                last = if x.abs() > loud * 0.3 { 0 } else { last + 1 };
                if last > 300 {
                    *x = 0.0;
                }
                *x += 0.004;
            }
            let read = analyze_audio(&audio, 8_000, &AnalyzeOptions::default());
            assert!(
                read.channels.iter().any(|c| c.text.contains("THE TEXT")),
                "{wpm} WPM: {:?}",
                read.channels
                    .iter()
                    .map(|c| (c.frequency_hz, &c.text))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_call_after_cq_or_test_is_spotted() {
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            ..AnalyzeOptions::default()
        };
        let spots = spots_from(&[channel("CQ TEST K8AXLR K8AXLR", "K8AXLR")], &opts);
        assert_eq!(spots.len(), 1);
        assert_eq!(spots[0].callsign, "K8AXLR");
        let cq = spots_from(&[channel("CQ W1AMXY", "W1AMXY")], &opts);
        assert_eq!(cq.len(), 1);
        assert_eq!(cq[0].callsign, "W1AMXY");
        let bare = spots_from(&[channel("K8AXLR K8AXLR", "K8AXLR")], &opts);
        assert!(bare.is_empty());
    }

    /// Copies where the call was right but the word in front of it was not.
    #[test]
    fn a_call_behind_a_broken_cq_or_doubled_call_is_spotted() {
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            ..AnalyzeOptions::default()
        };
        for (text, call) in [
            ("CQ 6 W1AMXY K", "W1AMXY"),
            ("CQ MT W1AMXY OE", "W1AMXY"),
            ("CQEC W1AMXY TT", "W1AMXY"),
            ("TEST KOIAXLR K8AXLR", "K8AXLR"),
            ("TEST K8AXLT K8AXLR", "K8AXLR"),
            ("CQ DE WEELAW W1AMXY", "W1AMXY"),
            ("CQ DE L E TM ETM W1AMXY", "W1AMXY"),
            ("CQ DE KIATRET K8AXLR K", "K8AXLR"),
            ("CQ TEE W1AMXY W1AMXY", "W1AMXY"),
        ] {
            let spots = spots_from(&[channel(text, call)], &opts);
            assert_eq!(spots.len(), 1, "{text}");
        }
        // Noise that keys like a call is not a doubled call (`DSHEE` and
        // `B5EI` are both a dah and eleven dits), and a long word between
        // CQ and a call is not a broken DE.
        for (text, call) in [
            ("SI DSHEE B5EI IEII", "B5EI"),
            ("CQ TEST DSHEE B5EI", "B5EI"),
            ("CQ NOISE W1AMXY", "W1AMXY"),
            ("TU W1AMXY", "W1AMXY"),
            ("T E DE I S5E II", "S5E"),
            ("K8AXLR DE W1AMXY TU K8AXLR", "K8AXLR"),
            ("DE EEE ISH 5NN 599 W1AMXY", "W1AMXY"),
        ] {
            assert!(
                spots_from(&[channel(text, call)], &opts).is_empty(),
                "{text}"
            );
        }
    }

    fn heard(freq: f32, snr: f32, text: &str) -> ChannelResult {
        ChannelResult {
            id: 0,
            frequency_hz: freq,
            wpm: 30.0,
            snr_db: snr,
            text: text.into(),
            chars: Vec::new(),
            callsigns: extract_sending_calls(text),
        }
    }

    #[test]
    fn a_loud_stations_splatter_copy_is_dropped() {
        let mut channels = vec![
            heard(600.0, 21.0, "CQ DE W1AMXY W1AMXY K"),
            heard(
                800.0,
                17.0,
                "CQ TEST DE K6AXSS K6AXSS CQ TEST DE K6AXSSK6AXSS",
            ),
            heard(
                995.0,
                9.0,
                "CQ TEST DE K6AXSS K6AXSS CQ TEST DE K6AXSSK6AXSS I E E E",
            ),
        ];
        drop_echoes(&mut channels);
        let left: Vec<f32> = channels.iter().map(|c| c.frequency_hz).collect();
        assert_eq!(left, vec![600.0, 800.0]);
    }

    #[test]
    fn stations_sending_different_text_all_stay() {
        // Same level difference and spacing, but a different station: kept.
        let mut channels = vec![
            heard(800.0, 17.0, "CQ TEST DE K6AXSS K6AXSS CQ TEST DE K6AXSS"),
            heard(995.0, 9.0, "CQ TEST DE N7AXZR N7AXZR CQ TEST DE N7AXZR"),
            // One short contest CQ: most letters match, the call does not.
            heard(500.0, 5.0, "CQ TEST DE K8AXLR"),
            // Same text but about as loud: two real stations, not splatter.
            heard(1300.0, 15.0, "CQ TEST DE K6AXSS K6AXSS CQ TEST DE K6AXSS"),
        ];
        drop_echoes(&mut channels);
        assert_eq!(channels.len(), 4);
    }

    fn timed(freq: f32, snr: f32, text: &str, start: f32, step: f32) -> ChannelResult {
        let mut ch = heard(freq, snr, text);
        ch.chars = text
            .chars()
            .enumerate()
            .map(|(k, c)| TimedChar {
                ch: c,
                time_sec: start + k as f32 * step,
            })
            .collect();
        ch
    }

    #[test]
    fn a_key_click_copy_under_another_call_is_dropped() {
        // The clicks copy the loud station in step, but bust its call.
        let mut channels = vec![
            timed(700.0, 30.0, "CQ TEST K1ABC K1ABC TEST", 0.0, 0.2),
            timed(390.0, 6.0, "CQ TEST K1ANE K1ABC TEST", 0.01, 0.2),
        ];
        drop_echoes(&mut channels);
        assert_eq!(channels.len(), 1);
        // The same words sent later by a weaker station are its own.
        let mut channels = vec![
            timed(700.0, 30.0, "CQ TEST K1ABC K1ABC TEST", 0.0, 0.2),
            timed(390.0, 6.0, "CQ TEST K1ANE K1ANE TEST", 5.0, 0.2),
        ];
        drop_echoes(&mut channels);
        assert_eq!(channels.len(), 2);
    }

    #[test]
    fn a_station_sending_the_same_exchange_in_step_is_kept() {
        // Same exchange, same instant, same speed, its own call: a station.
        let mut channels = vec![
            timed(700.0, 30.0, "5NN 05 5NN 05 DE K1ABC", 0.0, 0.2),
            timed(2_100.0, 18.0, "5NN 05 5NN 05 DE N2AXRP", 0.01, 0.2),
        ];
        drop_echoes(&mut channels);
        assert_eq!(channels.len(), 2);
        // An image kilohertz away copies the call too, even busted.
        let mut channels = vec![
            timed(700.0, 30.0, "5NN 05 5NN 05 DE K1AMXT", 0.0, 0.2),
            timed(2_100.0, 18.0, "5NN 05 5NN 05 DE K1ANXT", 0.01, 0.2),
        ];
        drop_echoes(&mut channels);
        assert_eq!(channels.len(), 1);
    }

    #[test]
    fn a_call_the_copy_also_spells_otherwise_is_held() {
        // Once each: left to the ledger.
        assert!(!outvoted_in_copy("CQ N6AMXU N6AMXV", "N6AMXU"));
        assert!(outvoted_in_copy("CQ N6AMXU N6AMXV N6AMXV", "N6AMXU"));
        assert!(outvoted_in_copy("N6AMXV TEST CQ N6AMXU N6AMXK", "N6AMXK"));
        assert!(outvoted_in_copy("N6AMXV TEST CQ N6AMXU N6AMXK", "N6AMXV"));
        assert!(!outvoted_in_copy("CQ N6AMXU N6AMXV N6AMXV", "N6AMXV"));
        // A call run into a K is not another spelling, nor is a portable.
        assert!(!outvoted_in_copy("CQ DE W8IXAA W8IXAAK", "W8IXAA"));
        assert!(!outvoted_in_copy("CQ W1AMXY W1AMXY/4", "W1AMXY"));
    }
}
