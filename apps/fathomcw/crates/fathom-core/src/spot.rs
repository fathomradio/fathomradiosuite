//! DX-cluster style spot lines.
//!
//! Logging programs and spot aggregators accept the classic `DX de SPOTTER:`
//! sentence. The line is padded so a simple scanner can split
//! it.

#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Spot {
    pub callsign: String,
    /// RF frequency in kHz, rounded to 0.1.
    pub frequency_khz: f64,
    /// Exact RF frequency in hertz. Click-to-tune uses this, not the rounded spot.
    pub rf_hz: f64,
    /// Audio or baseband offset of the carrier, Hz. Signed for IQ.
    pub frequency_hz: f32,
    pub wpm: f32,
    /// Estimated SNR inside the decoder bandwidth, dB.
    pub snr_db: f32,
    /// UTC time as `HHMM`.
    pub time_utc: String,
    /// Decoded text the call was taken from.
    pub text: String,
    /// Enough independent copies to publish on the cluster.
    #[cfg_attr(feature = "serde", serde(default))]
    pub confirmed: bool,
    /// Independent copies of this call near this frequency, inside the window.
    #[cfg_attr(feature = "serde", serde(default))]
    pub copies: u32,
    /// Copies required before this spot is confirmed.
    #[cfg_attr(feature = "serde", serde(default))]
    pub copies_needed: u32,
    /// The call is in the loaded Master.scp list.
    #[cfg_attr(feature = "serde", serde(default))]
    pub in_master: bool,
    /// Confirmed earlier, but no copy has been credited to it recently or
    /// the receiver is no longer tuned to it. Shown, never sent as news.
    #[cfg_attr(feature = "serde", serde(default))]
    pub stale: bool,
    /// Skimmer-quality tag sent on the telnet comment field.
    #[cfg_attr(feature = "serde", serde(default))]
    pub quality: SkimQuality,
}

/// What the telnet comment says about this spot.
///
/// `VALID` passed the copy rule or Master.scp. `BUSTED` is a one-character
/// miss of a call already confirmed on this frequency. `QSY` is a confirmed
/// call that moved farther than the frequency window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SkimQuality {
    #[default]
    #[cfg_attr(feature = "serde", serde(rename = "VALID"))]
    Valid,
    #[cfg_attr(feature = "serde", serde(rename = "BUSTED"))]
    Busted,
    #[cfg_attr(feature = "serde", serde(rename = "QSY"))]
    Qsy,
}

impl SkimQuality {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Valid => "VALID",
            Self::Busted => "BUSTED",
            Self::Qsy => "QSY",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_uppercase().as_str() {
            "VALID" | "V" => Some(Self::Valid),
            "BUSTED" | "B" => Some(Self::Busted),
            "QSY" | "Q" => Some(Self::Qsy),
            _ => None,
        }
    }
}

/// The amateur band a frequency is in, by its usual name in metres, or
/// `None` outside the bands.
#[must_use]
pub fn band_name(khz: f64) -> Option<&'static str> {
    Some(match khz {
        1_800.0..=2_000.0 => "160",
        3_500.0..=4_000.0 => "80",
        // 60 m channelized allocation (US channels and the WRC segment).
        5_330.0..=5_407.0 => "60",
        7_000.0..=7_300.0 => "40",
        10_100.0..=10_150.0 => "30",
        14_000.0..=14_350.0 => "20",
        18_068.0..=18_168.0 => "17",
        21_000.0..=21_450.0 => "15",
        24_890.0..=24_990.0 => "12",
        28_000.0..=29_700.0 => "10",
        50_000.0..=54_000.0 => "6",
        144_000.0..=148_000.0 => "2",
        _ => return None,
    })
}

#[must_use]
pub fn utc_hhmm() -> String {
    // The browser build has no OS clock. Callers there pass `time_utc` in.
    #[cfg(target_arch = "wasm32")]
    {
        "0000".into()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        hhmm_from_unix(secs)
    }
}

#[must_use]
pub fn hhmm_from_unix(secs: u64) -> String {
    let tod = secs % 86_400;
    let hh = tod / 3_600;
    let mm = (tod % 3_600) / 60;
    format!("{hh:02}{mm:02}")
}

/// NCDXF/IARU beacon calls. A spot of one of these is tagged `NCDXF`.
const NCDXF_BEACONS: &[&str] = &[
    "4U1UN", "VE8AT", "W6WX", "KH6RS", "ZL6B", "VK6RBP", "JA2IGY", "RR9O", "VR2B", "4S7B", "ZS6DN",
    "5Z4B", "4X6TU", "OH2B", "CS3B", "LU4AA", "OA4B", "YV5B",
];

/// `CQ`, `DE`, `DX`, `BEACON`, or `NCDXF` when the text or the call says so.
/// These are the tags loggers and aggregators read on the telnet comment.
///
/// The same rules as the page's spot list (web/src/spots-view.ts): the last
/// thing the station did wins. `CQ DX DE VP8AXDX` is a CQ. `K1AMXT DE N7AMQX`
/// after the CQ is an answer, tagged `DE`, the usual skimmer tag for a station
/// sending its own call without running.
#[must_use]
pub fn activity_tag(text: &str, call: &str) -> &'static str {
    let up = call.to_ascii_uppercase();
    let home = crate::callsign::base_call(&up);
    if NCDXF_BEACONS.contains(&home) {
        return "NCDXF";
    }
    let upper = text.to_ascii_uppercase();
    let tokens: Vec<&str> = upper
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '/')
        .filter(|token| !token.is_empty())
        .collect();
    if tokens
        .iter()
        .any(|token| *token == "BEACON" || *token == "VVV")
    {
        return "BEACON";
    }
    let mut last_cq = None;
    let mut last_answer = None;
    for (n, token) in tokens.iter().enumerate() {
        // A contest CQ is `TEST W1AMXY`. Reverse-beacon spots tag it CQ as well.
        if *token == "CQ" || *token == "TEST" {
            last_cq = Some(n);
        }
        if *token == "DE" && n > 0 && !home.is_empty() {
            let them = tokens[n - 1];
            let me = tokens.get(n + 1).copied().unwrap_or("");
            if crate::callsign::base_call(me) == home
                && crate::callsign::is_callsign(them)
                && crate::callsign::base_call(them) != home
            {
                last_answer = Some(n);
            }
        }
    }
    match (last_cq, last_answer) {
        (cq, Some(answer)) if cq.is_none_or(|cq| answer > cq) => "DE",
        (Some(_), _) => "CQ",
        _ if tokens.iter().any(|token| *token == "DX") => "DX",
        _ => "",
    }
}

/// Spotter call plus the skimmer `-#` suffix, at most 9 characters.
#[must_use]
pub fn spotter_id(spotter: &str) -> String {
    let base = spotter.split('-').next().unwrap_or(spotter).trim();
    let base = if base.is_empty() { "N0CALL" } else { base };
    let cut: String = base.chars().take(7).collect();
    format!("{cut}-#")
}

/// Fixed-column `DX de` line.
///
/// Loggers that read a local skimmer split on columns, not on runs of spaces:
/// spotter from column 7 up to `:`, frequency in 17–24, call in 27–38,
/// comment in 40–69, time in 71–74. The comment ends with `VALID`, `BUSTED`,
/// or `QSY`.
#[must_use]
pub fn format_cluster_spot(spotter: &str, spot: &Spot) -> String {
    let who = spotter_id(spotter);
    let mut head = format!("DX de {who}:");
    if head.len() < 16 {
        head = format!("{head:<16}");
    }
    let freq = format!("{:8.1}", spot.frequency_khz);
    let call = fit_call(&spot.callsign, CALL_COLUMNS);
    let call = format!("{call:<12}");
    let comment = comment_field(spot);
    let time = time4(&spot.time_utc);
    format!("{head}{freq}  {call} {comment} {time}Z")
}

/// Width of the call column in a cluster line. Loggers read the call from
/// these columns.
const CALL_COLUMNS: usize = 12;

/// The call as it fits the call column. A call that is too long loses its
/// portable designators, the one after the call first, before any letter is
/// cut: `VE3/K1AMXT/QRP` goes out as `VE3/K1AMXT`, never as a different call.
fn fit_call(call: &str, width: usize) -> String {
    let call = call.trim();
    if call.len() <= width {
        return call.to_string();
    }
    let home = crate::callsign::base_call(call);
    let parts: Vec<&str> = call.split('/').collect();
    if let Some(at) = parts.iter().position(|part| *part == home) {
        let before = parts[..at].join("/");
        let with_prefix = if before.is_empty() {
            home.to_string()
        } else {
            format!("{before}/{home}")
        };
        if with_prefix.len() <= width {
            return with_prefix;
        }
    }
    if home.len() <= width {
        return home.to_string();
    }
    home.chars().take(width).collect()
}

/// The cluster line as it goes out now, stamped with the time it is sent.
/// A spot is confirmed only after a second copy, minutes after it was first
/// heard; loggers and aggregators age spots out and sort them by this time,
/// so the send time is stamped, as other spotting networks do.
#[must_use]
pub fn format_cluster_spot_now(spotter: &str, spot: &Spot) -> String {
    let mut sent = spot.clone();
    sent.time_utc = utc_hhmm();
    format_cluster_spot(spotter, &sent)
}

fn comment_field(spot: &Spot) -> String {
    let snr = spot.snr_db.round().clamp(0.0, 999.0) as i32;
    let wpm = spot.wpm.round().clamp(0.0, 999.0) as i32;
    let activity = activity_tag(&spot.text, &spot.callsign);
    let left = format!("{snr:3} dB {wpm:3} WPM {activity:<6}");
    let comment = format!("{left:<24}{:>6}", spot.quality.label());
    debug_assert_eq!(comment.len(), 30, "{comment}");
    comment
}

fn time4(time_utc: &str) -> String {
    let digits: String = time_utc.chars().filter(|ch| ch.is_ascii_digit()).collect();
    if digits.len() >= 4 {
        digits[digits.len() - 4..].to_string()
    } else {
        format!("{digits:0>4}")
    }
}

/// A spot split the way loggers and spot aggregators split a local line.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedSpot {
    pub spotter: String,
    pub frequency_khz: f64,
    pub call: String,
    pub comment: String,
    pub time_utc: String,
    pub snr_db: i32,
    pub wpm: i32,
    pub activity: String,
    pub quality: SkimQuality,
}

/// Column parse used by loggers on a local skimmer port, plus the `dB` / `WPM`
/// scan an aggregator uses on the comment.
#[must_use]
pub fn parse_skimmer_spot(line: &str) -> Option<ParsedSpot> {
    if line.len() < 74 || &line.as_bytes()[..5] != b"DX de" {
        return None;
    }
    let spotter_end = line[6..].find(':')? + 6;
    let spotter = line[6..spotter_end].trim().to_string();
    if spotter.is_empty() {
        return None;
    }
    let frequency_khz: f64 = line.get(16..24)?.trim().parse().ok()?;
    let call = line.get(26..38)?.trim().to_string();
    if call.is_empty() {
        return None;
    }
    let comment = line.get(39..69)?.to_string();
    let time_utc = line.get(70..74)?.trim().to_string();
    let (snr_db, wpm) = snr_wpm(&comment)?;
    let quality = comment
        .split_whitespace()
        .rev()
        .find_map(SkimQuality::parse)
        .unwrap_or(SkimQuality::Valid);
    let activity = ["NCDXF", "BEACON", "CQ", "DE", "DX"]
        .into_iter()
        .find(|tag| comment.split_whitespace().any(|word| word == *tag))
        .unwrap_or("")
        .to_string();
    Some(ParsedSpot {
        spotter,
        frequency_khz,
        call,
        comment,
        time_utc,
        snr_db,
        wpm,
        activity,
        quality,
    })
}

/// Aggregator scan: digits, `dB`, digits, `WPM`, in that order.
fn snr_wpm(comment: &str) -> Option<(i32, i32)> {
    let words: Vec<&str> = comment.split_whitespace().collect();
    let db = words.iter().position(|word| *word == "dB")?;
    let wpm = words.iter().position(|word| *word == "WPM")?;
    if db == 0 || wpm == 0 || wpm <= db {
        return None;
    }
    let snr_db = words[db - 1].parse().ok()?;
    let wpm = words[wpm - 1].parse().ok()?;
    Some((snr_db, wpm))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pull spotter, kHz, and call out of a cluster line we (or a peer) sent.
    fn parse_cluster_spot(line: &str) -> Option<(String, f64, String)> {
        let rest = line.trim().strip_prefix("DX de ")?;
        let (spotter, rest) = rest.split_once(':')?;
        let mut parts = rest.split_whitespace();
        let freq: f64 = parts.next()?.parse().ok()?;
        let call = parts.next()?.to_string();
        if spotter.is_empty() || call.is_empty() {
            return None;
        }
        Some((spotter.to_string(), freq, call))
    }

    #[test]
    fn cluster_line_parses() {
        let spot = Spot {
            callsign: "W1AMXY".into(),
            frequency_khz: 7000.62,
            rf_hz: 7_000_620.0,
            frequency_hz: 620.0,
            wpm: 18.2,
            snr_db: 23.6,
            time_utc: "1730".into(),
            text: "CQ CQ DE W1AMXY".into(),
            confirmed: true,
            copies: 2,
            copies_needed: 2,
            in_master: false,
            stale: false,
            quality: SkimQuality::Valid,
        };
        let line = format_cluster_spot("N0CALL", &spot);
        let (who, freq, call) = parse_cluster_spot(&line).expect(&line);
        assert_eq!(who, "N0CALL-#");
        assert!((freq - 7000.6).abs() < 0.05, "{line}");
        assert_eq!(call, "W1AMXY");
        assert!(line.ends_with("1730Z"), "{line}");
        let parsed = parse_skimmer_spot(&line).expect(&line);
        assert_eq!(parsed.spotter, "N0CALL-#");
        assert!((parsed.frequency_khz - 7000.6).abs() < 0.05);
        assert_eq!(parsed.call, "W1AMXY");
        assert_eq!(parsed.time_utc, "1730");
        assert_eq!(parsed.snr_db, 24);
        assert_eq!(parsed.wpm, 18);
        assert_eq!(parsed.activity, "CQ");
        assert_eq!(parsed.quality, SkimQuality::Valid);
        assert_eq!(line.len(), 75, "{line}");
        assert_eq!(&line[16..24], "  7000.6");
        assert_eq!(line[26..38].trim(), "W1AMXY");
    }

    #[test]
    fn tags_land_in_the_comment_columns() {
        let mut spot = sample();
        spot.text = "DX DE W1AMXY".into();
        spot.quality = SkimQuality::Qsy;
        let dx = parse_skimmer_spot(&format_cluster_spot("K8AXLR", &spot)).unwrap();
        assert_eq!(dx.activity, "DX");
        assert_eq!(activity_tag("TEST K1AMXT/4", "K1AMXT/4"), "CQ");
        assert_eq!(activity_tag("K1AMXT DE N7AMQX 5NN", "N7AMQX"), "DE");
        assert_eq!(activity_tag("CQ DX DE VP8AXDX VP8AXDX K", "VP8AXDX"), "CQ");
        assert_eq!(
            activity_tag("CQ CQ DE N7AXZR K1AMXT DE N7AXZR", "N7AXZR"),
            "DE"
        );
        assert_eq!(
            activity_tag("K1AMXT DE N7AXZR TU CQ N7AXZR", "N7AXZR"),
            "CQ"
        );
        assert_eq!(activity_tag("K1AMXT DE N7AXZR/4", "N7AXZR"), "DE");
        assert_eq!(activity_tag("N7AXZR N7AXZR", "N7AXZR"), "");
        spot.text = "K1AMXT DE W1AMXY 5NN".into();
        let answer = parse_skimmer_spot(&format_cluster_spot("K8AXLR", &spot)).unwrap();
        assert_eq!(answer.activity, "DE");
        spot.text = "DX DE W1AMXY".into();
        assert_eq!(dx.quality, SkimQuality::Qsy);

        spot.callsign = "4U1UN".into();
        spot.text = "VVV DE 4U1UN".into();
        spot.quality = SkimQuality::Valid;
        let beacon = parse_skimmer_spot(&format_cluster_spot("K8AXLR", &spot)).unwrap();
        assert_eq!(beacon.activity, "NCDXF");

        spot.callsign = "W6WX".into();
        spot.text = "VVV DE W6WX".into();
        let other = parse_skimmer_spot(&format_cluster_spot("K8AXLR", &spot)).unwrap();
        assert_eq!(other.activity, "NCDXF");

        spot.callsign = "K6AXSS".into();
        spot.text = "VVV DE K6AXSS".into();
        spot.quality = SkimQuality::Busted;
        let bust = parse_skimmer_spot(&format_cluster_spot("K8AXLR", &spot)).unwrap();
        assert_eq!(bust.activity, "BEACON");
        assert_eq!(bust.quality, SkimQuality::Busted);
        assert!(bust.comment.contains("BUSTED"), "{}", bust.comment);
    }

    fn sample() -> Spot {
        Spot {
            callsign: "W1AMXY".into(),
            frequency_khz: 7000.62,
            rf_hz: 7_000_620.0,
            frequency_hz: 620.0,
            wpm: 18.2,
            snr_db: 23.6,
            time_utc: "1730".into(),
            text: "CQ CQ DE W1AMXY".into(),
            confirmed: true,
            copies: 2,
            copies_needed: 2,
            in_master: false,
            stale: false,
            quality: SkimQuality::Valid,
        }
    }

    /// A local skimmer port line has no mode word. `dB` and `WPM` sit in the
    /// comment. Columns are the ones loggers split: frequency 17–24, call
    /// 27–38, comment 40–69, time 71–74.
    #[test]
    fn columns_match_the_local_skimmer_format() {
        let line = format_cluster_spot(
            "W9AXYZ",
            &Spot {
                callsign: "W1AMXY".into(),
                frequency_khz: 7000.62,
                rf_hz: 7_000_620.0,
                frequency_hz: 620.0,
                wpm: 18.2,
                snr_db: 23.6,
                time_utc: "1730".into(),
                text: "CQ CQ DE W1AMXY".into(),
                confirmed: true,
                copies: 2,
                copies_needed: 2,
                in_master: false,
                stale: false,
                quality: SkimQuality::Valid,
            },
        );
        assert!(line.len() >= 75, "{line}");
        assert_eq!(&line.as_bytes()[..6], b"DX de ");
        assert_eq!(
            line.as_bytes().get(16..24),
            Some(b"  7000.6".as_slice()),
            "{line}"
        );
        assert_eq!(line.get(26..38).map(str::trim), Some("W1AMXY"), "{line}");
        let comment = line.get(39..69).unwrap_or("");
        assert!(
            comment.contains("dB") && comment.contains("WPM"),
            "{comment}"
        );
        assert!(
            !comment.split_whitespace().any(|word| word == "CW"),
            "{comment}"
        );
        assert_eq!(line.get(70..74), Some("1730"), "{line}");
        assert!(line.ends_with('Z'));
    }

    #[test]
    fn a_sent_spot_carries_the_send_time() {
        let spot = Spot {
            time_utc: "0033".into(),
            ..sample()
        };
        let before = utc_hhmm();
        let line = format_cluster_spot_now("N0CALL", &spot);
        let after = utc_hhmm();
        let time = line.get(70..74).unwrap_or("");
        assert!(time == before || time == after, "{line}");
        assert!(line.ends_with('Z'));
    }
}
