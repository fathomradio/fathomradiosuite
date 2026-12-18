use thiserror::Error;

/// Generators of the NASA / CCSDS rate-1/2 K=7 code, in octal.
const G0: u32 = 0o171;
const G1: u32 = 0o133;
const STATES: usize = 64;
const TAIL: usize = 6;

/// A convolutional block was not a binary codeword of this code.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FecError {
    #[error("bits must be 0 or 1")]
    NotBinary,
    #[error("coded length must be even")]
    OddLength,
    #[error("coded block is shorter than the {TAIL}-bit tail")]
    TooShort,
}

fn parity(bits: u32) -> u8 {
    (bits.count_ones() & 1) as u8
}

/// Shift `bit` into `state` (the six newest bits) and return the next state
/// plus the two coded bits.
fn step(state: u32, bit: u32) -> (u32, u8, u8) {
    let reg = ((state << 1) | (bit & 1)) & 0x7f;
    (reg & 0x3f, parity(reg & G0), parity(reg & G1))
}

/// Encode `bits` and a 6-bit zero tail. Each input bit becomes two output bits.
pub fn conv_encode(bits: &[u8]) -> Result<Vec<u8>, FecError> {
    if bits.iter().any(|bit| *bit > 1) {
        return Err(FecError::NotBinary);
    }
    let mut state = 0_u32;
    let mut out = Vec::with_capacity((bits.len() + TAIL) * 2);
    for &bit in bits.iter().chain([0_u8; TAIL].iter()) {
        let (next, a, b) = step(state, u32::from(bit));
        out.push(a);
        out.push(b);
        state = next;
    }
    debug_assert_eq!(state, 0);
    Ok(out)
}

/// Hard-decision decode. The returned bits omit the 6-bit tail.
pub fn conv_decode(coded: &[u8]) -> Result<Vec<u8>, FecError> {
    if coded.iter().any(|bit| *bit > 1) {
        return Err(FecError::NotBinary);
    }
    let pairs = coded.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return Err(FecError::OddLength);
    }
    let steps = pairs.len();
    if steps < TAIL {
        return Err(FecError::TooShort);
    }

    const INF: u32 = u32::MAX / 4;
    let mut metric = vec![INF; STATES];
    metric[0] = 0;
    let mut prev = vec![(0_u8, 0_u8); steps * STATES];

    for (t, pair) in pairs.enumerate() {
        let mut next_metric = vec![INF; STATES];
        for (state, &cost) in metric.iter().enumerate() {
            if cost >= INF {
                continue;
            }
            for bit in 0..2_u32 {
                let (next, o0, o1) = step(state as u32, bit);
                let dist = cost + u32::from(o0 != pair[0]) + u32::from(o1 != pair[1]);
                let next = next as usize;
                if dist < next_metric[next] {
                    next_metric[next] = dist;
                    prev[t * STATES + next] = (state as u8, bit as u8);
                }
            }
        }
        metric = next_metric;
    }

    let mut state = metric
        .iter()
        .enumerate()
        .min_by_key(|(_, cost)| *cost)
        .map(|(index, _)| index)
        .unwrap_or(0);
    let mut bits = vec![0_u8; steps];
    for t in (0..steps).rev() {
        let (previous, bit) = prev[t * STATES + state];
        bits[t] = bit;
        state = usize::from(previous);
    }
    bits.truncate(steps - TAIL);
    Ok(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_vector_for_generators_171_and_133() {
        let coded = conv_encode(&[1, 0, 1, 1]).unwrap();
        assert_eq!(
            coded,
            [1, 1, 0, 1, 1, 1, 0, 1, 1, 0, 0, 1, 1, 1, 0, 1, 0, 1, 1, 1]
        );
        assert_eq!(conv_decode(&coded).unwrap(), [1, 0, 1, 1]);
    }

    #[test]
    fn roundtrip_bytes() {
        let mut bits = Vec::new();
        for byte in b"Fathom" {
            for shift in (0..8).rev() {
                bits.push((byte >> shift) & 1);
            }
        }
        let coded = conv_encode(&bits).unwrap();
        assert_eq!(conv_decode(&coded).unwrap(), bits);
        assert_eq!(conv_decode(&conv_encode(&[]).unwrap()).unwrap(), []);
    }

    #[test]
    fn rejects_a_bad_block() {
        assert_eq!(conv_encode(&[2]), Err(FecError::NotBinary));
        assert_eq!(conv_decode(&[1, 0, 1]), Err(FecError::OddLength));
        assert_eq!(conv_decode(&[1, 0]), Err(FecError::TooShort));
    }
}
