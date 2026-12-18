use fathom_fec::TAIL;
use thiserror::Error;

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

fn binary(bits: &[u8]) -> Result<Vec<bool>, FecError> {
    bits.iter()
        .map(|bit| match bit {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(FecError::NotBinary),
        })
        .collect()
}

/// Encode a binary message with a terminated K=7 code.
pub fn conv_encode(bits: &[u8]) -> Result<Vec<u8>, FecError> {
    // Digital shifts left and the foundation shifts right. For a block
    // terminated at both ends, reverse time but keep each generator pair intact.
    let mut message = binary(bits)?;
    message.reverse();
    let mut coded = fathom_fec::encode(&message);
    reverse_pairs(&mut coded);
    Ok(coded.into_iter().map(u8::from).collect())
}

fn reverse_pairs(bits: &mut [bool]) {
    bits.reverse();
    for pair in bits.chunks_exact_mut(2) {
        pair.swap(0, 1);
    }
}

/// Decode hard decisions with a known zero tail.
pub fn conv_decode(coded: &[u8]) -> Result<Vec<u8>, FecError> {
    let mut bits = binary(coded)?;
    if bits.len() % 2 != 0 {
        return Err(FecError::OddLength);
    }
    let count = (bits.len() / 2)
        .checked_sub(TAIL)
        .ok_or(FecError::TooShort)?;
    reverse_pairs(&mut bits);
    let llrs = fathom_fec::hard_llr(&bits, 1.0);
    let decoded = fathom_fec::decode(&llrs, count).map_err(|_| FecError::TooShort)?;
    Ok(decoded.into_iter().rev().map(u8::from).collect())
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
    fn corrects_each_single_error_including_tail() {
        for input in [&[][..], &[1, 0, 1, 1]] {
            let mut coded = conv_encode(input).unwrap();
            for i in 0..coded.len() {
                coded[i] ^= 1;
                assert_eq!(conv_decode(&coded).unwrap(), input);
                coded[i] ^= 1;
            }
        }
        assert_eq!(conv_decode(&[2]), Err(FecError::NotBinary));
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
