//! Who was heard: the latest position, weather, telemetry and status of each
//! station, object and item.

use std::collections::HashMap;

use super::{
    Address, Aprs, Message, Position, Reading, Report, Switch, Telemetry, TelemetryNames, Weather,
};

/// The most entries kept. The one heard longest ago makes room.
pub const MAX_STATIONS: usize = 1000;
/// The most points kept of one track.
pub const MAX_TRACK: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Station,
    Object,
    Item,
}

/// One station, object or item, as last heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    pub name: String,
    pub what: What,
    /// The station that reported an object or an item.
    pub reported_by: Option<String>,
    /// The gateway that passed the last report on from another network.
    pub gateway: Option<String>,
    pub first_heard_ms: i64,
    pub last_heard_ms: i64,
    /// Reports, without digipeated copies.
    pub reports: u32,
    /// Digipeated copies of them.
    pub copies: u32,
    /// The way of the last report: its digipeaters, with `*` after one that
    /// repeated it. Empty when it was sent without any.
    pub path: Vec<String>,
    /// The last known position and when it was heard.
    pub position: Option<(i64, Position)>,
    /// Where it was before, oldest first, with the time each was heard. Only
    /// positions that differ are kept.
    pub track: Vec<(i64, f64, f64)>,
    pub status: Option<(i64, String)>,
    pub weather: Option<(i64, Weather)>,
    pub telemetry: Option<(i64, Telemetry)>,
    names: TelemetryNames,
}

impl Station {
    /// Telemetry values with the names and scale the station gave.
    #[must_use]
    pub fn readings(&self) -> Vec<Reading> {
        self.telemetry
            .as_ref()
            .map_or_else(Vec::new, |(_, t)| self.names.readings(t))
    }

    /// Telemetry switches with the names the station gave.
    #[must_use]
    pub fn switches(&self) -> Vec<Switch> {
        self.telemetry
            .as_ref()
            .map_or_else(Vec::new, |(_, t)| self.names.switches(t))
    }

    fn at(&mut self, now: i64, position: &Position) {
        if let Some(weather) = &position.extra.weather {
            self.weather = Some((now, weather.clone()));
        }
        if let Some(telemetry) = &position.extra.telemetry {
            self.telemetry = Some((now, telemetry.clone()));
        }
        if !position.is_known() {
            return;
        }
        if let Some((at, last)) = &self.position {
            if (last.lat, last.lon) != (position.lat, position.lon) {
                self.track.push((*at, last.lat, last.lon));
                if self.track.len() > MAX_TRACK {
                    self.track.remove(0);
                }
            }
        }
        self.position = Some((now, position.clone()));
    }
}

fn via(digipeater: &Address) -> String {
    let repeated = if digipeater.flag { "*" } else { "" };
    format!("{digipeater}{repeated}")
}

/// Everything heard since the start, in memory only.
#[derive(Clone, Debug, Default)]
pub struct Stations {
    heard: HashMap<String, Station>,
}

impl Stations {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Take in a report. Returns the key of the entry it changed.
    pub fn receive(&mut self, report: &Report) -> Option<String> {
        let (source, aprs) = report.said()?;
        let now = report.heard_at_ms;
        let heard_from = report.frame.source.to_string();
        let gateway = (heard_from != source).then_some(heard_from);
        let (what, name) = match aprs {
            Aprs::Object(o) => (What::Object, o.name.clone()),
            Aprs::Item(o) => (What::Item, o.name.clone()),
            _ => (What::Station, source.clone()),
        };
        // An object may have the name of a station without being it.
        let key = match what {
            What::Station => name.clone(),
            What::Object => format!("object:{name}"),
            What::Item => format!("item:{name}"),
        };
        if let Aprs::Object(o) | Aprs::Item(o) = aprs {
            if !o.live {
                return self.heard.remove(&key).map(|_| key);
            }
        }
        if !self.heard.contains_key(&key) && self.heard.len() >= MAX_STATIONS {
            let oldest = self
                .heard
                .iter()
                .min_by_key(|(_, s)| s.last_heard_ms)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.heard.remove(&oldest);
            }
        }
        let entry = self.heard.entry(key.clone()).or_insert_with(|| Station {
            name,
            what,
            reported_by: None,
            gateway: None,
            first_heard_ms: now,
            last_heard_ms: now,
            reports: 0,
            copies: 0,
            path: Vec::new(),
            position: None,
            track: Vec::new(),
            status: None,
            weather: None,
            telemetry: None,
            names: TelemetryNames::default(),
        });
        entry.last_heard_ms = now;
        if report.duplicate {
            entry.copies = entry.copies.saturating_add(1);
            return Some(key);
        }
        entry.path = report.frame.digipeaters.iter().map(via).collect();
        entry.reports = entry.reports.saturating_add(1);
        entry.gateway = gateway;
        match aprs {
            Aprs::Object(o) | Aprs::Item(o) => {
                // Any station may take over an object by reporting it.
                entry.reported_by = Some(source);
                entry.at(now, &o.position);
            }
            Aprs::Position(p) => entry.at(now, p),
            Aprs::MicE { position, status } => {
                entry.at(now, position);
                entry.status = Some((now, (*status).into()));
            }
            Aprs::Status { text, .. } => entry.status = Some((now, text.clone())),
            Aprs::Weather { weather, .. } => entry.weather = Some((now, weather.clone())),
            Aprs::Telemetry(t) => entry.telemetry = Some((now, t.clone())),
            // A definition counts only from the station it is about. Another
            // station could otherwise rename its values.
            Aprs::Message(Message::Text { to, text, .. }) if *to == entry.name => {
                entry.names.learn(text);
            }
            _ => {}
        }
        Some(key)
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Station> {
        self.heard.get(key)
    }

    /// Everything heard with its key, the most recent first.
    #[must_use]
    pub fn list(&self) -> Vec<(&str, &Station)> {
        let mut list: Vec<_> = self.heard.iter().map(|(k, s)| (k.as_str(), s)).collect();
        list.sort_by(|(a, x), (b, y)| y.last_heard_ms.cmp(&x.last_heard_ms).then(a.cmp(b)));
        list
    }

    pub fn clear(&mut self) {
        self.heard.clear();
    }
}
