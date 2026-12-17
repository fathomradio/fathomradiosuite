use serde::{Deserialize, Serialize};

use crate::callsign::Callsign;
use crate::grid::Grid;

/// The operator's station, copied into `STATION_CALLSIGN`, `MY_GRIDSQUARE`, and `MY_SIG`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StationProfile {
    pub id: Option<i64>,
    pub call: Callsign,
    pub operator: Option<Callsign>,
    pub grid: Option<Grid>,
    pub dxcc: Option<u16>,
    pub power_w: Option<f64>,
    pub antenna: Option<String>,
    pub rig: Option<String>,
    pub my_sig: Option<String>,
    pub my_sig_info: Option<String>,
    pub is_default: bool,
}

impl StationProfile {
    pub fn new(call: Callsign) -> Self {
        Self {
            id: None,
            call,
            operator: None,
            grid: None,
            dxcc: None,
            power_w: None,
            antenna: None,
            rig: None,
            my_sig: None,
            my_sig_info: None,
            is_default: false,
        }
    }
}
