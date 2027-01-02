use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// A UTC calendar date from an ADIF `D` field (`YYYYMMDD`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcDate {
    year: i32,
    month: u8,
    day: u8,
}

impl UtcDate {
    pub fn new(year: i32, month: u8, day: u8) -> Result<Self, DomainError> {
        if valid_ymd(year, month, day) {
            Ok(Self { year, month, day })
        } else {
            Err(DomainError::Date(format!("{year:04}{month:02}{day:02}")))
        }
    }

    /// The date now, in UTC. A clock set before 1970 reads as its first day.
    pub fn today() -> Self {
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 86_400);
        let first = Self {
            year: 1970,
            month: 1,
            day: 1,
        };
        Self::from_julian_day(first.julian_day() + days as i64).unwrap_or(first)
    }

    pub fn parse_adif(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim();
        if s.len() != 8 || !s.chars().all(|c| c.is_ascii_digit()) {
            return Err(DomainError::Date(s.to_string()));
        }
        let year: i32 = s[0..4]
            .parse()
            .map_err(|_| DomainError::Date(s.to_string()))?;
        let month: u8 = s[4..6]
            .parse()
            .map_err(|_| DomainError::Date(s.to_string()))?;
        let day: u8 = s[6..8]
            .parse()
            .map_err(|_| DomainError::Date(s.to_string()))?;
        Self::new(year, month, day).map_err(|_| DomainError::Date(s.to_string()))
    }

    pub fn to_adif(self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }

    pub fn to_cabrillo(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn year(self) -> i32 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }

    /// Astronomical Julian day number, the value Qt writes for `QDate`.
    pub fn julian_day(self) -> i64 {
        let year = self.year;
        let month = self.month as i32;
        let day = self.day as i32;
        let a = (14 - month) / 12;
        let y = i64::from(year) + 4800 - i64::from(a);
        let m = month + 12 * a - 3;
        i64::from(day) + ((153 * i64::from(m) + 2) / 5) + 365 * y + (y / 4) - (y / 100) + (y / 400)
            - 32045
    }

    pub fn from_julian_day(jd: i64) -> Result<Self, DomainError> {
        let mut l = jd + 68569;
        let n = (4 * l) / 146097;
        l -= (146097 * n + 3) / 4;
        let i = (4000 * (l + 1)) / 1_461_001;
        l = l - (1461 * i) / 4 + 31;
        let j = (80 * l) / 2447;
        let day = l - (2447 * j) / 80;
        l = j / 11;
        let month = j + 2 - 12 * l;
        let year = 100 * (n - 49) + i + l;
        Self::new(year as i32, month as u8, day as u8)
            .map_err(|_| DomainError::Date(format!("julian {jd}")))
    }
}

impl std::fmt::Display for UtcDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_adif())
    }
}

impl Serialize for UtcDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_adif())
    }
}

impl<'de> Deserialize<'de> for UtcDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_adif(&raw).map_err(serde::de::Error::custom)
    }
}

/// A UTC clock time from an ADIF `T` field (`HHMM` or `HHMMSS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcTime {
    hour: u8,
    minute: u8,
    second: u8,
}

impl UtcTime {
    pub fn new(hour: u8, minute: u8, second: u8) -> Result<Self, DomainError> {
        if hour <= 23 && minute <= 59 && second <= 59 {
            Ok(Self {
                hour,
                minute,
                second,
            })
        } else {
            Err(DomainError::Time(format!(
                "{hour:02}{minute:02}{second:02}"
            )))
        }
    }

    pub fn parse_adif(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim();
        if !s.chars().all(|c| c.is_ascii_digit()) {
            return Err(DomainError::Time(s.to_string()));
        }
        let (hour, minute, second) = match s.len() {
            4 => (parse_pair(&s[0..2])?, parse_pair(&s[2..4])?, 0),
            6 => (
                parse_pair(&s[0..2])?,
                parse_pair(&s[2..4])?,
                parse_pair(&s[4..6])?,
            ),
            _ => return Err(DomainError::Time(s.to_string())),
        };
        Self::new(hour, minute, second).map_err(|_| DomainError::Time(s.to_string()))
    }

    pub fn from_millis(millis: u32) -> Result<Self, DomainError> {
        if millis >= 86_400_000 {
            return Err(DomainError::Time(format!("{millis} ms")));
        }
        let total = millis / 1000;
        Self::new(
            (total / 3600) as u8,
            ((total / 60) % 60) as u8,
            (total % 60) as u8,
        )
    }

    pub fn to_adif(self) -> String {
        format!("{:02}{:02}{:02}", self.hour, self.minute, self.second)
    }

    pub fn to_cabrillo(self) -> String {
        format!("{:02}{:02}", self.hour, self.minute)
    }

    pub fn hour(self) -> u8 {
        self.hour
    }

    pub fn minute(self) -> u8 {
        self.minute
    }

    pub fn second(self) -> u8 {
        self.second
    }

    pub fn millis_since_midnight(self) -> u32 {
        (u32::from(self.hour) * 3600 + u32::from(self.minute) * 60 + u32::from(self.second)) * 1000
    }
}

impl std::fmt::Display for UtcTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_adif())
    }
}

impl Serialize for UtcTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_adif())
    }
}

impl<'de> Deserialize<'de> for UtcTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_adif(&raw).map_err(serde::de::Error::custom)
    }
}

fn parse_pair(s: &str) -> Result<u8, DomainError> {
    s.parse().map_err(|_| DomainError::Time(s.to_string()))
}

fn valid_ymd(year: i32, month: u8, day: u8) -> bool {
    if !(1000..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    day <= days_in_month(year, month)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_epoch_julian_day_round_trips() {
        let epoch = UtcDate::parse_adif("19700101").unwrap();
        assert_eq!(epoch.julian_day(), 2_440_588);
        assert_eq!(UtcDate::from_julian_day(2_440_588).unwrap(), epoch);
    }

    #[test]
    fn leap_day_and_a_normal_december_day() {
        assert!(UtcDate::parse_adif("20240229").is_ok());
        assert!(UtcDate::parse_adif("20230229").is_err());
        let day = UtcDate::parse_adif("20261217").unwrap();
        assert_eq!(UtcDate::from_julian_day(day.julian_day()).unwrap(), day);
        assert_eq!(day.to_cabrillo(), "2026-12-17");
    }

    #[test]
    fn time_accepts_hhmm_and_hhmmss() {
        let short = UtcTime::parse_adif("1944").unwrap();
        assert_eq!(short.to_adif(), "194400");
        assert_eq!(short.to_cabrillo(), "1944");
        assert_eq!(
            UtcTime::from_millis(short.millis_since_midnight()).unwrap(),
            short
        );
        assert!(UtcTime::parse_adif("196000").is_err());
    }
}
