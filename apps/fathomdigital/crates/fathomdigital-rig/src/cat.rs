use serde::{Deserialize, Serialize};

use crate::RigError;

/// Dial frequency in hertz. Zero is not a dial setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialHz(u64);

impl DialHz {
    /// `hz` when it is not zero.
    pub fn new(hz: u64) -> Result<Self, RigError> {
        if hz == 0 {
            Err(RigError::Dial)
        } else {
            Ok(Self(hz))
        }
    }

    /// Hertz.
    #[must_use]
    pub const fn hz(self) -> u64 {
        self.0
    }
}

/// Emission the rig is asked to use for a digital transmission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emission {
    Usb,
    Lsb,
    Cw,
    CwR,
    DigiU,
    DigiL,
    Fm,
    Am,
}

/// What FathomDigital asks a radio to do.
///
/// `set_ptt` is the only key line. Callers key it when the operator has
/// started a transmission, and they drop it when that transmission ends.
pub trait Cat {
    fn dial(&mut self) -> Result<DialHz, RigError>;
    fn set_dial(&mut self, hz: DialHz) -> Result<(), RigError>;
    fn emission(&mut self) -> Result<Emission, RigError>;
    fn set_emission(&mut self, emission: Emission) -> Result<(), RigError>;
    fn ptt(&mut self) -> Result<bool, RigError>;
    fn set_ptt(&mut self, keyed: bool) -> Result<(), RigError>;
}

/// Rig that remembers the last setting. PTT starts released.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRig {
    dial: DialHz,
    emission: Emission,
    ptt: bool,
}

impl Default for MemoryRig {
    fn default() -> Self {
        Self {
            dial: DialHz(14_074_000),
            emission: Emission::Usb,
            ptt: false,
        }
    }
}

impl MemoryRig {
    /// Rig parked on `dial` in USB, with PTT released.
    pub fn on(dial: DialHz) -> Self {
        Self {
            dial,
            emission: Emission::Usb,
            ptt: false,
        }
    }
}

impl Cat for MemoryRig {
    fn dial(&mut self) -> Result<DialHz, RigError> {
        Ok(self.dial)
    }

    fn set_dial(&mut self, hz: DialHz) -> Result<(), RigError> {
        self.dial = hz;
        Ok(())
    }

    fn emission(&mut self) -> Result<Emission, RigError> {
        Ok(self.emission)
    }

    fn set_emission(&mut self, emission: Emission) -> Result<(), RigError> {
        self.emission = emission;
        Ok(())
    }

    fn ptt(&mut self) -> Result<bool, RigError> {
        Ok(self.ptt)
    }

    fn set_ptt(&mut self, keyed: bool) -> Result<(), RigError> {
        self.ptt = keyed;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ptt_stays_down_until_asked() {
        let mut rig = MemoryRig::default();
        assert!(!rig.ptt().unwrap());
        assert_eq!(rig.dial().unwrap().hz(), 14_074_000);
        rig.set_emission(Emission::DigiU).unwrap();
        assert_eq!(rig.emission().unwrap(), Emission::DigiU);
        rig.set_ptt(true).unwrap();
        assert!(rig.ptt().unwrap());
        assert!(DialHz::new(0).is_err());
    }
}
