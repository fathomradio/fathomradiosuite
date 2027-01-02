//! Published transmitter data: what a satellite sends and hears, and how.
//!
//! These are nominal frequencies at the satellite, written down by volunteers.
//! They are for display and for choosing a downlink to listen to. An uplink
//! here is never a command for equipment.

use serde_json::{json, Value};

/// Frequencies outside this range are mistakes in the data, Hz.
const SANE_HZ: std::ops::RangeInclusive<u64> = 1_000_000..=100_000_000_000;
const MAX_TEXT: usize = 120;

/// A passband in Hz, low end first. Both ends are equal for one frequency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    pub low: u64,
    pub high: u64,
}

/// What an operator looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Fm,
    /// A transponder for SSB and CW.
    Linear,
    Digital,
    Sstv,
    /// CW that is not a transponder, such as a beacon.
    Cw,
    Other,
}

impl Kind {
    /// A word for storage and the page.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fm => "fm",
            Self::Linear => "linear",
            Self::Digital => "digital",
            Self::Sstv => "sstv",
            Self::Cw => "cw",
            Self::Other => "other",
        }
    }
}

/// One transmitter, or a pair of a downlink and the uplink that feeds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmitter {
    pub catalog_id: u64,
    pub description: String,
    pub kind: Kind,
    pub mode: String,
    pub downlink: Option<Band>,
    pub uplink: Option<Band>,
    pub uplink_mode: Option<String>,
    /// The high end of the uplink comes down at the low end of the downlink.
    pub inverting: bool,
    pub baud: Option<u32>,
    /// It is known to belong to the amateur service.
    pub amateur: bool,
    /// Nobody has confirmed it yet.
    pub unconfirmed: bool,
    /// The day of the last change, `YYYY-MM-DD`.
    pub updated: String,
}

impl Transmitter {
    /// As the page reads it.
    pub fn to_json(&self) -> Value {
        let band = |b: Option<Band>| b.map(|b| [b.low, b.high]);
        json!({
            "satellite": self.catalog_id,
            "description": self.description,
            "kind": self.kind.label(),
            "mode": self.mode,
            "downlink": band(self.downlink),
            "uplink": band(self.uplink),
            "uplinkMode": self.uplink_mode,
            "inverting": self.inverting,
            "baud": self.baud,
            "amateur": self.amateur,
            "unconfirmed": self.unconfirmed,
            "updated": self.updated,
        })
    }
}

/// The active transmitters of a list, and how many entries could not be used.
#[derive(Debug, Default)]
pub struct Transmitters {
    pub active: Vec<Transmitter>,
    pub skipped: usize,
}

/// One short line of somebody else's text.
fn line(value: &Value) -> String {
    let text = value.as_str().unwrap_or_default();
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.trim().chars().take(MAX_TEXT).collect()
}

/// None without a frequency. An error when there is one that cannot be right.
fn band(low: &Value, high: &Value) -> Result<Option<Band>, ()> {
    let hz = |v: &Value| match v {
        Value::Null => Ok(None),
        v => v
            .as_u64()
            .filter(|hz| SANE_HZ.contains(hz))
            .map(Some)
            .ok_or(()),
    };
    Ok(match (hz(low)?, hz(high)?) {
        (None, None) => None,
        (Some(one), None) | (None, Some(one)) => Some(Band {
            low: one,
            high: one,
        }),
        (Some(low), Some(high)) => Some(Band {
            low: low.min(high),
            high: low.max(high),
        }),
    })
}

fn kind(transponder: bool, mode: &str, uplink_mode: Option<&str>, description: &str) -> Kind {
    let voice = |m: &str| matches!(m, "USB" | "LSB" | "SSB" | "CW");
    if mode == "SSTV" || description.to_uppercase().contains("SSTV") {
        Kind::Sstv
    } else if transponder && voice(mode) && uplink_mode.is_none_or(voice) {
        Kind::Linear
    } else {
        match mode {
            "FM" | "FMN" => Kind::Fm,
            "CW" => Kind::Cw,
            "" | "UNKNOWN" | "USB" | "LSB" | "SSB" | "AM" | "DSB" => Kind::Other,
            _ => Kind::Digital,
        }
    }
}

/// Read a JSON list of transmitters as SatNOGS DB gives it. Entries that are
/// not active are left out and not counted.
///
/// # Errors
///
/// The text is not such a list.
pub fn import_transmitters(text: &str) -> Result<Transmitters, String> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(text) else {
        return Err("expected a list of transmitters".into());
    };
    let mut out = Transmitters::default();
    for entry in &entries {
        if entry["status"].as_str() != Some("active") {
            continue;
        }
        let id = entry["norad_cat_id"].as_u64().filter(|id| *id > 0);
        let bands = (
            band(&entry["downlink_low"], &entry["downlink_high"]),
            band(&entry["uplink_low"], &entry["uplink_high"]),
        );
        let (Some(catalog_id), (Ok(downlink), Ok(uplink))) = (id, bands) else {
            out.skipped += 1;
            continue;
        };
        if downlink.is_none() && uplink.is_none() {
            out.skipped += 1;
            continue;
        }
        let (description, mode) = (line(&entry["description"]), line(&entry["mode"]));
        let uplink_mode = Some(line(&entry["uplink_mode"])).filter(|m| !m.is_empty());
        let transponder = entry["type"].as_str() == Some("Transponder");
        out.active.push(Transmitter {
            catalog_id,
            kind: kind(transponder, &mode, uplink_mode.as_deref(), &description),
            description,
            mode,
            downlink,
            uplink,
            uplink_mode,
            inverting: entry["invert"].as_bool() == Some(true),
            baud: entry["baud"]
                .as_f64()
                .filter(|b| (1.0..1e9).contains(b))
                .map(|b| b.round() as u32),
            amateur: entry["service"].as_str() == Some("Amateur"),
            unconfirmed: entry["unconfirmed"].as_bool() == Some(true),
            updated: line(&entry["updated"]).chars().take(10).collect(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(change: Value) -> Value {
        let mut entry = json!({
            "description": "Mode U/V", "type": "Transponder", "status": "active",
            "uplink_low": 435_100_000, "uplink_high": 435_150_000, "uplink_mode": "LSB",
            "downlink_low": 145_900_000, "downlink_high": 145_950_000, "mode": "USB",
            "invert": true, "baud": 0.0, "norad_cat_id": 99_901, "service": "Amateur",
            "unconfirmed": false, "updated": "2026-01-02T03:04:05Z",
        });
        for (key, value) in change.as_object().unwrap() {
            entry[key] = value.clone();
        }
        entry
    }

    fn one(change: Value) -> Transmitter {
        let read = import_transmitters(&json!([entry(change)]).to_string()).unwrap();
        assert_eq!((read.active.len(), read.skipped), (1, 0));
        read.active.into_iter().next().unwrap()
    }

    #[test]
    fn a_transponder_keeps_both_bands_and_its_inversion() {
        let t = one(json!({}));
        assert_eq!(t.kind, Kind::Linear);
        assert_eq!(t.uplink.unwrap().high, 435_150_000);
        assert!(t.inverting && t.amateur && !t.unconfirmed);
        assert_eq!((t.baud, t.updated.as_str()), (None, "2026-01-02"));
        let v = t.to_json();
        assert_eq!(v["downlink"], json!([145_900_000, 145_950_000]));
    }

    #[test]
    fn kinds_follow_the_mode() {
        let single =
            |mode: &str| one(json!({"type": "Transmitter", "mode": mode, "uplink_mode": null}));
        for (mode, kind) in [
            ("FM", Kind::Fm),
            ("FMN", Kind::Fm),
            ("SSTV", Kind::Sstv),
            ("CW", Kind::Cw),
            ("GMSK", Kind::Digital),
            ("UNKNOWN", Kind::Other),
            ("USB", Kind::Other),
        ] {
            assert_eq!(single(mode).kind, kind, "{mode}");
        }
        assert_eq!(
            one(json!({"mode": "FM", "uplink_mode": "FM"})).kind,
            Kind::Fm
        );
        assert_eq!(
            one(json!({"mode": "FM", "description": "Voice and sstv"})).kind,
            Kind::Sstv
        );
        let mixed = json!({"mode": "AFSK", "uplink_mode": "CW"});
        assert_eq!(one(mixed).kind, Kind::Digital);
    }

    #[test]
    fn odd_entries_are_left_out_and_counted() {
        let list = json!([
            entry(json!({"status": "inactive"})),
            entry(json!({"norad_cat_id": null})),
            entry(json!({"downlink_low": 5})),
            entry(json!({"downlink_low": -1})),
            entry(
                json!({"downlink_low": null, "downlink_high": null, "uplink_low": null, "uplink_high": null})
            ),
            entry(
                json!({"downlink_low": 145_950_000, "downlink_high": 145_900_000, "description": "a\nb"})
            ),
            7,
        ]);
        let read = import_transmitters(&list.to_string()).unwrap();
        assert_eq!((read.active.len(), read.skipped), (1, 4));
        assert_eq!(read.active[0].downlink.unwrap().low, 145_900_000);
        assert_eq!(read.active[0].description, "a b");
        for text in ["", "{}", "<html>"] {
            assert!(import_transmitters(text).is_err(), "{text}");
        }
    }
}
