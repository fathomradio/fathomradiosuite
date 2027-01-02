/// The 50 US states scored by WAS. DC is not a WAS state.
pub const US_STATES: &[&str] = &[
    "AL", "AK", "AZ", "AR", "CA", "CO", "CT", "DE", "FL", "GA", "HI", "ID", "IL", "IN", "IA", "KS",
    "KY", "LA", "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ", "NM", "NY",
    "NC", "ND", "OH", "OK", "OR", "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT", "VA", "WA", "WV",
    "WI", "WY",
];

/// ADIF DXCC entity code for the United States of America.
pub const USA_DXCC: u16 = 291;
/// ADIF DXCC entity code for Canada.
pub const CANADA_DXCC: u16 = 1;
/// Alaska and Hawaii are states with DXCC entities of their own.
pub const ALASKA_DXCC: u16 = 6;
pub const HAWAII_DXCC: u16 = 110;

pub fn is_us_state(raw: &str) -> bool {
    let state = raw.trim().to_ascii_uppercase();
    US_STATES.contains(&state.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_states_and_not_dc() {
        assert_eq!(US_STATES.len(), 50);
        assert!(is_us_state("ma"));
        assert!(!is_us_state("DC"));
        assert!(!is_us_state("ON"));
    }
}
