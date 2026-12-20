use serde::{Deserialize, Serialize};

use crate::callsign::Callsign;
use crate::grid::Grid;
use crate::refs::{parse_park_list, ParkRef, SummitRef};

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

/// Where the station is operating from, for `MY_SIG` and `MY_SIG_INFO`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "refs", rename_all = "lowercase")]
pub enum ProfilePlace {
    /// No activity: clears `MY_SIG`.
    Home,
    /// POTA, one or more parks separated by commas.
    Parks(String),
    /// SOTA, one summit.
    Summit(String),
}

/// A change to the station profile, shared by the CLI and the window. A
/// field left `None` keeps its value; an empty string clears it (except the
/// call, which a profile always has).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileEdit {
    pub call: Option<String>,
    pub operator: Option<String>,
    pub grid: Option<String>,
    pub power: Option<String>,
    pub antenna: Option<String>,
    pub rig: Option<String>,
    pub place: Option<ProfilePlace>,
}

impl ProfileEdit {
    /// True when nothing would change.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Apply the change to the current profile, or start one. Every value is
    /// checked first, so an error leaves nothing half-applied. The result is
    /// the default profile.
    pub fn apply(&self, current: Option<StationProfile>) -> Result<StationProfile, String> {
        let text = |v: &str| {
            let v = v.trim();
            if v.chars().any(char::is_control) {
                Err("values cannot hold control characters".to_string())
            } else {
                Ok((!v.is_empty()).then(|| v.to_string()))
            }
        };
        let call = match self.call.as_deref().map(text).transpose()?.flatten() {
            Some(call) => Some(Callsign::parse(&call).map_err(|e| e.to_string())?),
            None if self.call.is_some() => return Err("the station call cannot be empty".into()),
            None => None,
        };
        let mut profile = match (current, call) {
            (Some(mut p), Some(call)) => {
                p.call = call;
                p
            }
            (Some(p), None) => p,
            (None, Some(call)) => StationProfile::new(call),
            (None, None) => return Err("there is no station profile yet; give a call".into()),
        };
        if let Some(op) = &self.operator {
            profile.operator = text(op)?
                .map(|op| Callsign::parse(&op).map_err(|e| e.to_string()))
                .transpose()?;
        }
        if let Some(grid) = &self.grid {
            profile.grid = text(grid)?
                .map(|g| Grid::parse(&g).map_err(|e| e.to_string()))
                .transpose()?;
        }
        if let Some(power) = &self.power {
            profile.power_w = match text(power)? {
                None => None,
                Some(p) => match p.parse::<f64>() {
                    Ok(w) if w.is_finite() && w > 0.0 => Some(w),
                    _ => return Err(format!("power must be watts above zero, not {p}")),
                },
            };
        }
        if let Some(antenna) = &self.antenna {
            profile.antenna = text(antenna)?;
        }
        if let Some(rig) = &self.rig {
            profile.rig = text(rig)?;
        }
        match &self.place {
            None => {}
            Some(ProfilePlace::Home) => {
                profile.my_sig = None;
                profile.my_sig_info = None;
            }
            Some(ProfilePlace::Parks(parks)) => {
                let refs = parse_park_list(parks).map_err(|e| e.to_string())?;
                let refs: Vec<&str> = refs.iter().map(ParkRef::as_str).collect();
                profile.my_sig = Some("POTA".into());
                profile.my_sig_info = Some(refs.join(","));
            }
            Some(ProfilePlace::Summit(summit)) => {
                let summit = SummitRef::parse(summit).map_err(|e| e.to_string())?;
                profile.my_sig = Some("SOTA".into());
                profile.my_sig_info = Some(summit.as_str().to_string());
            }
        }
        profile.is_default = true;
        Ok(profile)
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    fn edit() -> ProfileEdit {
        ProfileEdit::default()
    }

    #[test]
    fn an_edit_starts_changes_and_clears_a_profile() {
        assert!(edit().apply(None).is_err());
        let first = ProfileEdit {
            call: Some("n0call".into()),
            grid: Some("fn31".into()),
            power: Some("5".into()),
            place: Some(ProfilePlace::Parks("US-9998, US-9997".into())),
            ..edit()
        }
        .apply(None)
        .unwrap();
        assert_eq!(first.call.as_str(), "N0CALL");
        assert_eq!(first.grid.as_ref().map(Grid::as_str), Some("FN31"));
        assert_eq!(first.power_w, Some(5.0));
        assert_eq!(first.my_sig.as_deref(), Some("POTA"));
        assert_eq!(first.my_sig_info.as_deref(), Some("US-9998,US-9997"));
        assert!(first.is_default);

        // Untouched fields stay; empty ones clear; home clears the activity.
        let second = ProfileEdit {
            power: Some(String::new()),
            rig: Some("  QRP rig ".into()),
            place: Some(ProfilePlace::Home),
            ..edit()
        }
        .apply(Some(first.clone()))
        .unwrap();
        assert_eq!(second.call, first.call);
        assert_eq!(second.grid, first.grid);
        assert_eq!(second.power_w, None);
        assert_eq!(second.rig.as_deref(), Some("QRP rig"));
        assert_eq!((second.my_sig, second.my_sig_info), (None, None));
    }

    #[test]
    fn a_bad_value_changes_nothing() {
        let current = ProfileEdit {
            call: Some("N0CALL".into()),
            ..edit()
        }
        .apply(None)
        .unwrap();
        for bad in [
            ProfileEdit {
                call: Some(" ".into()),
                ..edit()
            },
            ProfileEdit {
                grid: Some("ZZ99".into()),
                ..edit()
            },
            ProfileEdit {
                power: Some("-1".into()),
                ..edit()
            },
            ProfileEdit {
                power: Some("NaN".into()),
                ..edit()
            },
            ProfileEdit {
                operator: Some("not a call".into()),
                ..edit()
            },
            ProfileEdit {
                antenna: Some("a\u{7}b".into()),
                ..edit()
            },
            ProfileEdit {
                place: Some(ProfilePlace::Parks("US-9998,nope".into())),
                ..edit()
            },
            ProfileEdit {
                place: Some(ProfilePlace::Summit("nope".into())),
                ..edit()
            },
        ] {
            assert!(bad.apply(Some(current.clone())).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_place_serializes_for_the_window() {
        let json = serde_json::to_string(&ProfilePlace::Summit("W1/HA-001".into())).unwrap();
        assert_eq!(json, r#"{"kind":"summit","refs":"W1/HA-001"}"#);
        let home: ProfilePlace = serde_json::from_str(r#"{"kind":"home"}"#).unwrap();
        assert_eq!(home, ProfilePlace::Home);
    }
}
