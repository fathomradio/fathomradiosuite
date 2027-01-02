use crate::error::DomainError;

/// Parse an ADIF `FREQ` value in megahertz into hertz.
///
/// The conversion is decimal, not binary floating point, so `14.025` and `14.02500`
/// both become `14_025_000`.
pub fn parse_mhz_to_hz(raw: &str) -> Result<u64, DomainError> {
    let s = raw.trim();
    if s.is_empty() || s.starts_with('-') || s.starts_with('+') {
        return Err(DomainError::Frequency(s.to_string()));
    }
    let (whole, frac) = match s.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (s, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return Err(DomainError::Frequency(s.to_string()));
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) {
        return Err(DomainError::Frequency(s.to_string()));
    }
    let mut mhz: u64 = if whole.is_empty() {
        0
    } else {
        whole
            .parse()
            .map_err(|_| DomainError::Frequency(s.to_string()))?
    };
    let mut digits: Vec<u8> = frac.bytes().collect();
    let mut round_up = false;
    if digits.len() > 6 {
        round_up = digits[6] >= b'5';
        digits.truncate(6);
    }
    while digits.len() < 6 {
        digits.push(b'0');
    }
    let mut micros: u64 = std::str::from_utf8(&digits)
        .unwrap_or("0")
        .parse()
        .map_err(|_| DomainError::Frequency(s.to_string()))?;
    if round_up {
        micros += 1;
        if micros == 1_000_000 {
            micros = 0;
            mhz += 1;
        }
    }
    let hz = mhz.saturating_mul(1_000_000).saturating_add(micros);
    if hz == 0 {
        return Err(DomainError::Frequency(s.to_string()));
    }
    Ok(hz)
}

/// Render hertz as a megahertz string without trailing zeros.
pub fn mhz_string(hz: u64) -> String {
    let whole = hz / 1_000_000;
    let frac = hz % 1_000_000;
    if frac == 0 {
        return whole.to_string();
    }
    let mut rendered = format!("{whole}.{frac:06}");
    while rendered.ends_with('0') {
        rendered.pop();
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_meters_cw_is_stable() {
        assert_eq!(parse_mhz_to_hz("14.025").unwrap(), 14_025_000);
        assert_eq!(parse_mhz_to_hz("14.02500").unwrap(), 14_025_000);
        assert_eq!(mhz_string(14_025_000), "14.025");
    }

    #[test]
    fn rounds_past_six_decimals() {
        assert_eq!(parse_mhz_to_hz("14.0250005").unwrap(), 14_025_001);
        assert_eq!(parse_mhz_to_hz("14.9999999").unwrap(), 15_000_000);
    }
}
