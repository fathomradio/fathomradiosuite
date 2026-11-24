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
    for chunk in bytes.chunks_exact(2) {
        i.push((f32::from(chunk[0]) - 127.5) / 128.0);
        q.push((f32::from(chunk[1]) - 127.5) / 128.0);
    }
    (i, q)
}

/// Low-pass then keep every `factor`-th sample.
///
/// A boxcar average aliases anything between the new Nyquist and the old one
/// straight into the passband. This is a windowed-sinc FIR whose cutoff sits
/// just under the output Nyquist, then a plain downsample.
#[must_use]
pub fn decimate_iq(i: &[f32], q: &[f32], factor: usize) -> (Vec<f32>, Vec<f32>) {
    let factor = factor.max(1);
    if factor == 1 {
        let n = i.len().min(q.len());
        return (i[..n].to_vec(), q[..n].to_vec());
    }
    let taps = lowpass_taps(factor);
    let i = fir_filter(i, &taps);
    let q = fir_filter(q, &taps);
    let n = i.len().min(q.len()) / factor;
    let mut out_i = Vec::with_capacity(n);
    let mut out_q = Vec::with_capacity(n);
    for block in 0..n {
        let at = block * factor + taps.len() / 2;
        if at >= i.len() || at >= q.len() {
            break;
        }
        out_i.push(i[at]);
        out_q.push(q[at]);
    }
    (out_i, out_q)
}

/// Hamming-windowed sinc. Cutoff is 0.9 / factor, in cycles per input sample.
fn lowpass_taps(factor: usize) -> Vec<f32> {
    let taps = (factor.saturating_mul(16).max(31)) | 1;
    let cutoff = 0.90 / factor as f32;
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
        let window =
            0.54 - 0.46 * (2.0 * std::f32::consts::PI * n as f32 / (taps - 1) as f32).cos();
        let coeff = sinc * window;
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

fn fir_filter(input: &[f32], taps: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0; input.len()];
    for (n, sample) in out.iter_mut().enumerate() {
        let mut acc = 0.0;
        for (k, tap) in taps.iter().enumerate() {
            if n >= k {
                acc += tap * input[n - k];
            }
        }
        *sample = acc;
    }
    out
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
        let rms = |samples: &[f32]| -> f32 {
            let skip = samples.len() / 5;
            let body = &samples[skip..];
            (body.iter().map(|s| s * s).sum::<f32>() / body.len() as f32).sqrt()
        };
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
}
