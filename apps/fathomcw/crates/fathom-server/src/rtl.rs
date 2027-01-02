//! rtl_tcp client. The dongle speaks a tiny command header and then a stream
//! of unsigned 8-bit IQ. This is one SDR source, not the only one: SoapySDR
//! and sound-card IQ are the same complex samples once they are in memory.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const SET_FREQUENCY: u8 = 0x01;
const SET_SAMPLE_RATE: u8 = 0x02;
const SET_GAIN_MODE: u8 = 0x03;
const SET_TUNER_GAIN: u8 = 0x04;
const SET_FREQ_CORRECTION: u8 = 0x05;
const SET_AGC_MODE: u8 = 0x08;
const SET_DIRECT_SAMPLING: u8 = 0x09;

/// HF controls for an rtl_tcp dongle. Direct sampling uses the Q branch for HF.
#[derive(Clone, Debug, PartialEq)]
pub struct RtlHf {
    /// Tuner gain in dB. `None` leaves the tuner in automatic gain.
    pub gain_db: Option<f32>,
    pub agc: bool,
    /// 0 off, 1 I branch, 2 Q branch.
    pub direct_sampling: u8,
    pub ppm: i32,
}

impl Default for RtlHf {
    fn default() -> Self {
        Self {
            gain_db: None,
            agc: true,
            direct_sampling: 2,
            ppm: 0,
        }
    }
}

pub struct RtlTcp {
    stream: TcpStream,
}

impl RtlTcp {
    pub fn connect(addr: &str, center_hz: u32, sample_rate: u32) -> Result<Self, String> {
        let mut stream =
            TcpStream::connect(addr).map_err(|err| format!("rtl_tcp {addr}: {err}"))?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
        let mut header = [0_u8; 12];
        stream
            .read_exact(&mut header)
            .map_err(|err| format!("rtl_tcp header: {err}"))?;
        if &header[0..4] != b"RTL0" {
            return Err("rtl_tcp did not send an RTL0 header".into());
        }
        send_cmd(&mut stream, SET_SAMPLE_RATE, sample_rate)?;
        send_cmd(&mut stream, SET_FREQUENCY, center_hz)?;
        Ok(Self { stream })
    }

    /// Move the dongle center. Spot math then uses this as the dial.
    pub fn set_frequency(&mut self, hz: u32) -> Result<(), String> {
        send_cmd(&mut self.stream, SET_FREQUENCY, hz)
    }

    /// Gain, AGC, direct sampling, and ppm. Sent as rtl_tcp command bytes.
    pub fn apply_hf(&mut self, hf: &RtlHf) -> Result<(), String> {
        let manual = hf.gain_db.is_some();
        send_cmd(&mut self.stream, SET_GAIN_MODE, u32::from(manual))?;
        if let Some(gain) = hf.gain_db {
            let tenth = (gain * 10.0).round().clamp(0.0, 500.0) as u32;
            send_cmd(&mut self.stream, SET_TUNER_GAIN, tenth)?;
        }
        send_cmd(&mut self.stream, SET_AGC_MODE, u32::from(hf.agc))?;
        let branch = u32::from(hf.direct_sampling.min(2));
        send_cmd(&mut self.stream, SET_DIRECT_SAMPLING, branch)?;
        send_cmd(&mut self.stream, SET_FREQ_CORRECTION, hf.ppm as u32)?;
        Ok(())
    }

    pub fn read_iq(&mut self, pairs: usize) -> Result<(Vec<f32>, Vec<f32>), String> {
        let mut bytes = vec![0_u8; pairs * 2];
        self.stream
            .read_exact(&mut bytes)
            .map_err(|err| err.to_string())?;
        Ok(iq_from_u8(&bytes))
    }
}

fn send_cmd(stream: &mut TcpStream, cmd: u8, value: u32) -> Result<(), String> {
    let mut packet = [0_u8; 5];
    packet[0] = cmd;
    packet[1..].copy_from_slice(&value.to_be_bytes());
    stream.write_all(&packet).map_err(|err| err.to_string())
}

/// Unsigned 8-bit IQ centered on 127.5, as rtl_tcp sends it.
#[must_use]
pub fn iq_from_u8(bytes: &[u8]) -> (Vec<f32>, Vec<f32>) {
    let pairs = bytes.len() / 2;
    let mut i = Vec::with_capacity(pairs);
    let mut q = Vec::with_capacity(pairs);
    for chunk in bytes.as_chunks::<2>().0 {
        i.push((f32::from(chunk[0]) - 127.5) / 128.0);
        q.push((f32::from(chunk[1]) - 127.5) / 128.0);
    }
    (i, q)
}

/// Low-pass then keep every `factor`-th sample, for one buffer on its own.
///
/// A live stream should use [`IqDecimator`], which carries the filter history
/// from one read to the next.
#[must_use]
pub fn decimate_iq(i: &[f32], q: &[f32], factor: usize) -> (Vec<f32>, Vec<f32>) {
    IqDecimator::new(factor).push(i, q)
}

/// Streaming complex decimator.
///
/// The output is complex at `rate / factor`, so it holds `±rate / (2 * factor)`.
/// Anything past that edge folds back onto the wrong side of the center, so
/// the low-pass has to be closed before the output Nyquist, not after it. The
/// cutoff sits at 86% of that edge and the stopband starts just under it.
///
/// A filter that steep is long, and its length counts in input samples. So a
/// wide input first goes through a short filter to a rate in between, where
/// the steep one has less to do. The short one only keeps out what would fold
/// onto the band that is kept.
pub struct IqDecimator {
    coarse: Option<Stage>,
    fine: Stage,
}

impl IqDecimator {
    #[must_use]
    pub fn new(factor: usize) -> Self {
        let factor = factor.max(1);
        // Products for each input sample, by how much the first stage takes.
        let cost = |first: usize| {
            let coarse = if first > 1 {
                coarse_taps(first, factor).len() as f32 / first as f32
            } else {
                0.0
            };
            coarse + FINE_TAPS as f32 / first as f32
        };
        let first = (1..=factor / 2)
            .filter(|first| factor.is_multiple_of(*first))
            .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
            .unwrap_or(1);
        Self {
            coarse: (first > 1).then(|| Stage::new(first, coarse_taps(first, factor))),
            fine: Stage::new(factor / first, fine_taps(factor / first)),
        }
    }

    pub fn push(&mut self, i: &[f32], q: &[f32]) -> (Vec<f32>, Vec<f32>) {
        match &mut self.coarse {
            Some(coarse) => {
                let (i, q) = coarse.push(i, q);
                self.fine.push(&i, &q)
            }
            None => self.fine.push(i, q),
        }
    }
}

/// One filter that keeps every `factor`-th sample.
///
/// Only the kept samples are computed, and the last `taps` input samples are
/// carried into the next read so a block boundary leaves no gap or click.
struct Stage {
    factor: usize,
    /// The same from both ends, so they need no reversing.
    taps: Vec<f32>,
    hist_i: Vec<f32>,
    hist_q: Vec<f32>,
    /// Input samples to skip before the next kept output.
    phase: usize,
}

impl Stage {
    fn new(factor: usize, taps: Vec<f32>) -> Self {
        let keep = taps.len() - 1;
        Self {
            factor,
            taps,
            hist_i: vec![0.0; keep],
            hist_q: vec![0.0; keep],
            phase: 0,
        }
    }

    fn push(&mut self, i: &[f32], q: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let n = i.len().min(q.len());
        let keep = self.taps.len() - 1;
        let mut buf_i = std::mem::take(&mut self.hist_i);
        let mut buf_q = std::mem::take(&mut self.hist_q);
        buf_i.extend_from_slice(&i[..n]);
        buf_q.extend_from_slice(&q[..n]);
        let mut out_i = Vec::with_capacity(n / self.factor + 1);
        let mut out_q = Vec::with_capacity(n / self.factor + 1);
        // `at` is the newest input sample of the window, in `buf` coordinates.
        let mut at = keep + self.phase;
        while at < buf_i.len() {
            out_i.push(product(&self.taps, &buf_i[at - keep..=at]));
            out_q.push(product(&self.taps, &buf_q[at - keep..=at]));
            at += self.factor;
        }
        self.phase = at - buf_i.len();
        let tail = buf_i.len() - keep;
        self.hist_i = buf_i.split_off(tail);
        self.hist_q = buf_q.split_off(tail);
        (out_i, out_q)
    }
}

/// The sum of the products, in lanes that the compiler can work out at once.
fn product(a: &[f32], b: &[f32]) -> f32 {
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let mut lanes = [0.0f32; 8];
    for (a, b) in a.iter().zip(b) {
        for (lane, (a, b)) in lanes.iter_mut().zip(a.iter().zip(b)) {
            *lane += a * b;
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    lanes.iter().sum::<f32>() + rest
}

/// Cutoff as a fraction of the output Nyquist.
const PASSBAND: f32 = 0.86;

/// Taps of the steep filter for each of its factor.
const FINE_TAPS: usize = 48;

/// Hamming-windowed sinc, 48 taps per factor. The cutoff is `0.43 / factor`
/// cycles per input sample, so the transition band ends just inside the
/// output Nyquist at `0.5 / factor`.
fn fine_taps(factor: usize) -> Vec<f32> {
    if factor == 1 {
        return vec![1.0];
    }
    let taps = (factor.saturating_mul(FINE_TAPS).max(95)) | 1;
    lowpass_taps(taps, PASSBAND * 0.5 / factor as f32, |turn| {
        0.54 - 0.46 * turn.cos()
    })
}

/// Blackman-windowed sinc for a first stage of `first` out of `factor`. It is
/// even over what the whole keeps, and closed, by more than 70 dB, where
/// something would fold onto that.
fn coarse_taps(first: usize, factor: usize) -> Vec<f32> {
    let (first, factor) = (first as f32, factor as f32);
    let transition = 1.0 / first - 1.0 / factor;
    let taps = (5.6 / transition).ceil() as usize | 1;
    lowpass_taps(taps, 0.5 / first, |turn| {
        0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos()
    })
}

/// A sinc that is closed from `cutoff` cycles per sample on, under a window
/// over one turn, with a gain of 1.
fn lowpass_taps(taps: usize, cutoff: f32, window: impl Fn(f32) -> f32) -> Vec<f32> {
    let mid = (taps / 2) as f32;
    let mut coeffs = Vec::with_capacity(taps);
    let mut sum = 0.0f32;
    for n in 0..taps {
        let x = n as f32 - mid;
        let sinc = if x.abs() < 1e-6 {
            2.0 * cutoff
        } else {
            (2.0 * std::f32::consts::PI * cutoff * x).sin() / (std::f32::consts::PI * x)
        };
        let coeff = sinc * window(2.0 * std::f32::consts::PI * n as f32 / (taps - 1) as f32);
        sum += coeff;
        coeffs.push(coeff);
    }
    if sum.abs() > 1e-9 {
        for coeff in &mut coeffs {
            *coeff /= sum;
        }
    }
    coeffs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn unsigned_iq_is_centered() {
        let (i, q) = iq_from_u8(&[127, 128, 255, 0]);
        assert!(i[0].abs() < 0.02, "{}", i[0]);
        assert!(q[1] < -0.9, "{}", q[1]);
    }

    #[test]
    fn reads_the_rtl0_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.write_all(b"RTL0").unwrap();
            sock.write_all(&[0_u8; 8]).unwrap();
            let mut cmd = [0_u8; 5];
            use std::io::Read;
            sock.read_exact(&mut cmd).unwrap();
            sock.read_exact(&mut cmd).unwrap();
            sock.write_all(&[127, 127, 200, 50]).unwrap();
        });
        let mut rtl = RtlTcp::connect(&addr.to_string(), 14_070_000, 240_000).unwrap();
        let (i, q) = rtl.read_iq(2).unwrap();
        assert_eq!(i.len(), 2);
        assert!(q[0].abs() < 0.05);
    }

    #[test]
    fn a_dropped_stream_returns_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.write_all(b"RTL0").unwrap();
            sock.write_all(&[0_u8; 8]).unwrap();
            let mut cmd = [0_u8; 5];
            use std::io::Read;
            sock.read_exact(&mut cmd).unwrap();
            sock.read_exact(&mut cmd).unwrap();
            drop(sock);
        });
        let mut rtl = RtlTcp::connect(&addr.to_string(), 14_070_000, 240_000).unwrap();
        let err = rtl.read_iq(32).unwrap_err();
        assert!(!err.is_empty(), "{err}");
    }

    #[test]
    fn hf_commands_are_the_rtl_tcp_opcodes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let recorded = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.write_all(b"RTL0").unwrap();
            sock.write_all(&[0_u8; 8]).unwrap();
            let mut cmds = Vec::new();
            let mut packet = [0_u8; 5];
            use std::io::Read;
            for _ in 0..7 {
                sock.read_exact(&mut packet).unwrap();
                cmds.push((
                    packet[0],
                    u32::from_be_bytes(packet[1..].try_into().unwrap()),
                ));
            }
            cmds
        });
        let mut rtl = RtlTcp::connect(&addr.to_string(), 14_025_000, 240_000).unwrap();
        rtl.apply_hf(&RtlHf {
            gain_db: Some(20.0),
            agc: true,
            direct_sampling: 2,
            ppm: -3,
        })
        .unwrap();
        let cmds = recorded.join().unwrap();
        assert_eq!(cmds[0].0, 0x02);
        assert_eq!(cmds[1], (0x01, 14_025_000));
        assert_eq!(cmds[2], (0x03, 1), "manual gain");
        assert_eq!(cmds[3], (0x04, 200), "20.0 dB is 200 tenths");
        assert_eq!(cmds[4], (0x08, 1), "AGC on");
        assert_eq!(cmds[5], (0x09, 2), "Q-branch direct sampling");
        assert_eq!(cmds[6].0, 0x05);
        assert_eq!(cmds[6].1 as i32, -3);
    }

    #[test]
    fn the_fir_rejects_what_would_alias() {
        let rate = 24_000u32;
        let factor = 10usize;
        let n = 8_000usize;
        let tone = |hz: f32| -> Vec<f32> {
            (0..n)
                .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin())
                .collect()
        };
        let zeros = vec![0.0; n];
        let (kept, _) = decimate_iq(&tone(800.0), &zeros, factor);
        let (aliased, _) = decimate_iq(&tone(6_000.0), &zeros, factor);
        let in_band = rms(&kept);
        let folded = rms(&aliased);
        assert!(in_band > 0.2, "in-band tone collapsed: {in_band}");
        assert!(
            in_band / folded > 30.0,
            "alias rejection {in_band:.3} / {folded:.4} is under 30 dB-ish"
        );
    }

    fn rms(samples: &[f32]) -> f32 {
        let skip = samples.len() / 5;
        let body = &samples[skip..];
        (body.iter().map(|s| s * s).sum::<f32>() / body.len() as f32).sqrt()
    }

    fn complex_tone(rate: u32, hz: f32, n: usize) -> (Vec<f32>, Vec<f32>) {
        let w = 2.0 * std::f64::consts::PI * f64::from(hz) / f64::from(rate);
        let i = (0..n).map(|k| (w * k as f64).cos() as f32).collect();
        let q = (0..n).map(|k| (w * k as f64).sin() as f32).collect();
        (i, q)
    }

    /// rtl_tcp at 240 kHz down to 24 kHz. A station 12 to 22 kHz off the
    /// center must not fold back onto the other side (14043.0 with the
    /// center at 14031.0 spotted at 14019.0).
    #[test]
    fn stations_past_the_output_edge_do_not_fold_back() {
        let rate = 240_000u32;
        let factor = 10usize;
        let n = 96_000usize;
        for hz in [
            12_000.0f32,
            13_000.0,
            15_000.0,
            18_000.0,
            21_600.0,
            -12_000.0,
            -16_000.0,
        ] {
            let (i, q) = complex_tone(rate, hz, n);
            let (oi, oq) = decimate_iq(&i, &q, factor);
            let mag: Vec<f32> = oi
                .iter()
                .zip(&oq)
                .map(|(a, b)| (a * a + b * b).sqrt())
                .collect();
            let level = rms(&mag);
            assert!(
                level < 0.01,
                "{hz} Hz leaked into the 24 kHz slice at {level:.4}"
            );
        }
        for hz in [0.0f32, 3_000.0, -7_000.0, 9_000.0] {
            let (i, q) = complex_tone(rate, hz, n);
            let (oi, oq) = decimate_iq(&i, &q, factor);
            let mag: Vec<f32> = oi
                .iter()
                .zip(&oq)
                .map(|(a, b)| (a * a + b * b).sqrt())
                .collect();
            let level = rms(&mag);
            assert!(
                level > 0.9,
                "{hz} Hz is inside the slice but came out at {level:.3}"
            );
        }
    }

    #[test]
    fn a_wide_input_is_kept_even_and_nothing_folds_in() {
        for (rate, factor) in [(2_500_000u32, 100), (10_000_000, 400), (2_500_000, 10)] {
            let out = rate as f32 / factor as f32;
            let level = |hz: f32| {
                let (i, q) = complex_tone(rate, hz, 60 * factor * 4);
                let (oi, oq) = decimate_iq(&i, &q, factor);
                let mag: Vec<f32> = oi.iter().zip(&oq).map(|(a, b)| a.hypot(*b)).collect();
                // After the filters have filled.
                rms(&mag[mag.len() / 2..])
            };
            for part in [-0.38, 0.0, 0.2, 0.38] {
                let kept = level(part * out);
                assert!((kept - 1.0).abs() < 0.02, "{factor}: {part} is {kept}");
            }
            // Around every rate that a stage in between could have.
            for times in 1..=6 {
                for part in [-0.3, 0.1] {
                    let hz = (times as f32 * factor as f32 / 20.0).ceil() * out + part * out;
                    let folded = level(hz);
                    assert!(folded < 0.003, "{factor}: {hz} Hz at {folded}");
                }
            }
        }
    }

    #[test]
    fn streaming_reads_match_one_buffer() {
        let rate = 240_000u32;
        let (i, q) = complex_tone(rate, 4_321.0, 50_000);
        let (whole_i, whole_q) = decimate_iq(&i, &q, 10);
        let mut dec = IqDecimator::new(10);
        let mut got_i = Vec::new();
        let mut got_q = Vec::new();
        for (ci, cq) in i.chunks(4_097).zip(q.chunks(4_097)) {
            let (a, b) = dec.push(ci, cq);
            got_i.extend(a);
            got_q.extend(b);
        }
        assert_eq!(got_i.len(), whole_i.len());
        for k in 0..got_i.len() {
            assert!((got_i[k] - whole_i[k]).abs() < 1e-5, "I differs at {k}");
            assert!((got_q[k] - whole_q[k]).abs() < 1e-5, "Q differs at {k}");
        }
        assert_eq!(whole_i.len(), 5_000, "one output per factor inputs");
    }
}
