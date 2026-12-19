//! Decode raw I/Q bytes and count clipped samples.

use crate::recording::Datatype;

/// One complex sample, I then Q, scaled so full scale is about ±1.
pub type Iq = [f32; 2];

/// Decode whole samples from `bytes`. Returns the samples and how many were
/// clipped: a component at the integer full-scale code, or a float component
/// at or beyond ±1.0. `bytes.len()` must be a multiple of the sample size.
pub fn decode(datatype: Datatype, bytes: &[u8]) -> (Vec<Iq>, usize) {
    let size = datatype.sample_bytes();
    debug_assert_eq!(bytes.len() % size, 0);
    let mut out = Vec::with_capacity(bytes.len() / size);
    let mut clipped = 0;
    for chunk in bytes.chunks_exact(size) {
        let (i, q, clip) = match datatype {
            Datatype::Cu8 => {
                let f = |b: u8| (f32::from(b) - 127.5) / 127.5;
                (
                    f(chunk[0]),
                    f(chunk[1]),
                    chunk[..2].iter().any(|&b| b == 0 || b == 255),
                )
            }
            Datatype::Ci8 => {
                let (a, b) = (chunk[0] as i8, chunk[1] as i8);
                let clip = [a, b].iter().any(|&v| v == i8::MIN || v == i8::MAX);
                (f32::from(a) / 128.0, f32::from(b) / 128.0, clip)
            }
            Datatype::Ci16Le | Datatype::Ci16Be => {
                let read = |s: &[u8]| {
                    let raw = [s[0], s[1]];
                    if datatype == Datatype::Ci16Le {
                        i16::from_le_bytes(raw)
                    } else {
                        i16::from_be_bytes(raw)
                    }
                };
                let (a, b) = (read(&chunk[0..2]), read(&chunk[2..4]));
                let clip = [a, b].iter().any(|&v| v == i16::MIN || v == i16::MAX);
                (f32::from(a) / 32768.0, f32::from(b) / 32768.0, clip)
            }
            Datatype::Cf32Le | Datatype::Cf32Be => {
                let read = |s: &[u8]| {
                    let raw = [s[0], s[1], s[2], s[3]];
                    if datatype == Datatype::Cf32Le {
                        f32::from_le_bytes(raw)
                    } else {
                        f32::from_be_bytes(raw)
                    }
                };
                let (a, b) = (read(&chunk[0..4]), read(&chunk[4..8]));
                let clip = [a, b].iter().any(|v| !v.is_finite() || v.abs() >= 1.0);
                (a, b, clip)
            }
        };
        clipped += usize::from(clip);
        out.push([i, q]);
    }
    (out, clipped)
}

/// Encode samples in `datatype`, appending to `out`. This is the inverse of
/// [`decode`]: integer codes are rounded to the nearest step and limited to
/// the type's range, so values beyond full scale record as clipped. NaN is
/// written as zero. Decoding and re-encoding any integer recording gives back
/// the same bytes.
pub fn encode(datatype: Datatype, samples: &[Iq], out: &mut Vec<u8>) {
    out.reserve(samples.len() * datatype.sample_bytes());
    let clean = |v: f32| if v.is_nan() { 0.0 } else { v };
    for &[i, q] in samples {
        for v in [clean(i), clean(q)] {
            match datatype {
                Datatype::Cu8 => out.push((v * 127.5 + 127.5).round().clamp(0.0, 255.0) as u8),
                Datatype::Ci8 => out.push((v * 128.0).round().clamp(-128.0, 127.0) as i8 as u8),
                Datatype::Ci16Le | Datatype::Ci16Be => {
                    let code = (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                    out.extend_from_slice(&if datatype == Datatype::Ci16Le {
                        code.to_le_bytes()
                    } else {
                        code.to_be_bytes()
                    });
                }
                Datatype::Cf32Le => out.extend_from_slice(&v.to_le_bytes()),
                Datatype::Cf32Be => out.extend_from_slice(&v.to_be_bytes()),
            }
        }
    }
}
