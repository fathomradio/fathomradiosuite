/// CRC-16/ISO-HDLC (poly 0x1021 reflected, init 0xFFFF, xorout 0xFFFF).
///
/// AX.25 stores this value little-endian after the frame. A frame that already
/// includes that FCS checks as `0x0F47`, the complement of residue `0xF0B8`.
#[must_use]
pub fn crc16_iso_hdlc(data: &[u8]) -> u16 {
    let mut crc = 0xffff_u16;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            if crc & 1 == 1 {
                crc = (crc >> 1) ^ 0x8408;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_vector_and_empty_frame() {
        assert_eq!(crc16_iso_hdlc(b"123456789"), 0x906e);
        assert_eq!(crc16_iso_hdlc(b""), 0x0000);
    }

    #[test]
    fn residue_of_a_good_frame_is_stable() {
        let crc = crc16_iso_hdlc(b"123456789");
        let mut framed = b"123456789".to_vec();
        framed.push((crc & 0xff) as u8);
        framed.push((crc >> 8) as u8);
        assert_eq!(crc16_iso_hdlc(&framed), 0x0f47);
    }
}
