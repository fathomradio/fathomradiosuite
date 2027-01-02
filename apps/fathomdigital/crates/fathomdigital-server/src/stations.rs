//! Heard APRS stations as the window and the shared map show them.

use fathom_ipc::MapNotice;
use fathomdigital_modes::packet::stations::{Station, Stations, What};
use fathomdigital_modes::packet::{symbol_name, Position, Reading, Report, Switch, Weather};
use serde::Serialize;

/// Where something is, and what came with it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub heard_ms: i64,
    pub lat: f64,
    pub lon: f64,
    pub precision_km: f64,
    /// The report is blurred on purpose: this is the middle of an area.
    pub blurred: bool,
    pub course_deg: Option<u16>,
    pub speed_knots: Option<f64>,
    pub altitude_m: Option<f64>,
    pub range_km: Option<f64>,
    /// Table and code, such as `/>`, and what it stands for.
    pub symbol: String,
    pub symbol_name: Option<String>,
    pub comment: String,
    /// Where it was before, oldest first.
    pub track: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WeatherView {
    pub heard_ms: i64,
    pub wind_from_deg: Option<u16>,
    pub wind_ms: Option<f64>,
    pub gust_ms: Option<f64>,
    pub temperature_c: Option<f64>,
    pub rain_hour_mm: Option<f64>,
    pub rain_day_mm: Option<f64>,
    pub rain_since_midnight_mm: Option<f64>,
    pub snow_day_mm: Option<f64>,
    pub humidity_percent: Option<u8>,
    pub pressure_hpa: Option<f64>,
    pub sunlight_wm2: Option<u16>,
    /// The codes of the program and the instrument, as sent.
    pub equipment: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadingView {
    pub name: String,
    pub value: f64,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SwitchView {
    pub name: String,
    pub label: String,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TelemetryView {
    pub heard_ms: i64,
    pub sequence: String,
    pub readings: Vec<ReadingView>,
    pub switches: Vec<SwitchView>,
}

/// One station, object or item.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StationView {
    pub name: String,
    /// `station`, `object` or `item`.
    pub what: &'static str,
    pub reported_by: Option<String>,
    pub gateway: Option<String>,
    pub first_heard_ms: i64,
    pub last_heard_ms: i64,
    pub reports: u32,
    pub copies: u32,
    pub path: Vec<String>,
    pub place: Option<Place>,
    pub status: Option<String>,
    pub weather: Option<WeatherView>,
    pub telemetry: Option<TelemetryView>,
}

/// What a report changed. `station` is `None` when it was taken down.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StationNews {
    pub key: String,
    pub station: Option<Box<StationView>>,
    /// The report gave a position, and was not a copy of an earlier one.
    #[serde(skip)]
    pub placed: bool,
}

impl StationNews {
    /// The map item for a position that was just heard, or `None` for
    /// anything else. Each station is one item: the ID is its address, so a
    /// new beacon replaces the last one. An object or an item is one too,
    /// labelled with the station that reported it. When one is taken down
    /// nothing is sent, and the last observation ages on the map.
    #[must_use]
    pub fn map_notice(&self) -> Option<MapNotice> {
        let station = self.station.as_ref()?;
        let place = station.place.as_ref()?;
        if !self.placed {
            return None;
        }
        let label = match &station.reported_by {
            Some(by) => format!("{} ({by})", station.name),
            None => station.name.clone(),
        };
        let mut path = place.track.clone();
        if !path.is_empty() {
            path.push([place.lat, place.lon]);
        }
        Some(MapNotice {
            event_id: format!("aprs:{}", self.key),
            layer: "aprs".into(),
            label,
            // A file does not know when it was heard.
            utc_ms: (place.heard_ms > 0).then_some(place.heard_ms),
            lat: Some(place.lat),
            lon: Some(place.lon),
            precision_km: Some(place.precision_km),
            path,
            source: "fathomdigital".into(),
            ..MapNotice::default()
        })
    }
}

/// Take `report` into `stations` and say what changed.
pub fn news(stations: &mut Stations, report: &Report) -> Option<StationNews> {
    let key = stations.receive(report)?;
    let station = stations.get(&key).map(|s| Box::new(view(s)));
    let position = report.said().and_then(|(_, aprs)| aprs.position());
    Some(StationNews {
        key,
        station,
        placed: !report.duplicate && position.is_some_and(Position::is_known),
    })
}

fn view(s: &Station) -> StationView {
    StationView {
        name: s.name.clone(),
        what: match s.what {
            What::Station => "station",
            What::Object => "object",
            What::Item => "item",
        },
        reported_by: s.reported_by.clone(),
        gateway: s.gateway.clone(),
        first_heard_ms: s.first_heard_ms,
        last_heard_ms: s.last_heard_ms,
        reports: s.reports,
        copies: s.copies,
        path: s.path.clone(),
        place: s.position.as_ref().map(|(heard_ms, p)| Place {
            heard_ms: *heard_ms,
            lat: p.lat,
            lon: p.lon,
            precision_km: p.precision_m / 1000.0,
            blurred: p.ambiguity > 0,
            course_deg: p.extra.course_deg,
            speed_knots: p.extra.speed_knots,
            altitude_m: p.extra.altitude_m,
            range_km: p.extra.range_km,
            symbol: format!("{}{}", p.symbol.0, p.symbol.1),
            symbol_name: symbol_name(p.symbol),
            comment: p.comment.clone(),
            track: s.track.iter().map(|(_, lat, lon)| [*lat, *lon]).collect(),
        }),
        status: s.status.as_ref().map(|(_, text)| text.clone()),
        weather: s.weather.as_ref().map(|(at, w)| weather(*at, w)),
        telemetry: s.telemetry.as_ref().map(|(at, t)| TelemetryView {
            heard_ms: *at,
            sequence: t.sequence.clone(),
            readings: s
                .readings()
                .into_iter()
                .map(|Reading { name, value, unit }| ReadingView { name, value, unit })
                .collect(),
            switches: s
                .switches()
                .into_iter()
                .map(|Switch { name, label, on }| SwitchView { name, label, on })
                .collect(),
        }),
    }
}

fn weather(heard_ms: i64, w: &Weather) -> WeatherView {
    WeatherView {
        heard_ms,
        wind_from_deg: w.wind_from_deg,
        wind_ms: w.wind_ms,
        gust_ms: w.gust_ms,
        temperature_c: w.temperature_c,
        rain_hour_mm: w.rain_hour_mm,
        rain_day_mm: w.rain_day_mm,
        rain_since_midnight_mm: w.rain_since_midnight_mm,
        snow_day_mm: w.snow_day_mm,
        humidity_percent: w.humidity_percent,
        pressure_hpa: w.pressure_hpa,
        sunlight_wm2: w.sunlight_wm2,
        equipment: w.equipment.clone(),
    }
}
