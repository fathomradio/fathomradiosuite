//! `profile`: the station a session logs as, and `parks` / `summits`: the
//! offline catalogs the operator supplies.
//!
//! Nothing here downloads anything. A catalog is a CSV file the operator
//! already has, such as a park list or a summit list, and an import replaces
//! matching references in one transaction.

use std::collections::BTreeMap;
use std::fs;

use fathomlogger_core::{Callsign, Grid, LogbookStore, ParkRef, StationProfile, SummitRef};
use fathomlogger_db::{CatalogPlace, SqliteLogbook};

const PROFILE_USAGE: &str = "usage: fathomlogger profile DB [--call CALL] [--operator CALL] \
[--grid GRID] [--power WATTS] [--antenna TEXT] [--rig TEXT] [--park REF[,REF...] | --summit REF | --home]";
const PARKS_USAGE: &str = "usage: fathomlogger parks import DB FILE.csv | parks search DB QUERY";
const SUMMITS_USAGE: &str =
    "usage: fathomlogger summits import DB FILE.csv | summits search DB QUERY";

/// Catalog rows `search` prints.
const SEARCH_LIMIT: usize = 25;
/// Rejected catalog rows listed before the rest are counted.
const SHOWN_ERRORS: usize = 10;

fn open(path: &str) -> Result<SqliteLogbook, String> {
    SqliteLogbook::open(path).map_err(|e| format!("{path}: {e}"))
}

/// Show the default station profile, or change it. Options not given keep
/// their current value; `--home` clears the park or summit.
pub fn profile(args: Vec<String>) -> Result<String, String> {
    let (db, rest) = args.split_first().ok_or(PROFILE_USAGE)?;
    if db.starts_with("--") {
        return Err(PROFILE_USAGE.into());
    }
    let mut flags = BTreeMap::new();
    let mut home = false;
    let mut iter = rest.iter();
    while let Some(name) = iter.next() {
        if name == "--home" {
            home = true;
            continue;
        }
        const VALUED: [&str; 8] = [
            "--call",
            "--operator",
            "--grid",
            "--power",
            "--antenna",
            "--rig",
            "--park",
            "--summit",
        ];
        if !VALUED.contains(&name.as_str()) {
            return Err(PROFILE_USAGE.into());
        }
        let value = iter
            .next()
            .filter(|v| !v.starts_with("--") && !v.chars().any(char::is_control))
            .ok_or_else(|| format!("missing value for {name}"))?;
        if flags.insert(name.as_str(), value.trim()).is_some() {
            return Err(format!("{name} was given twice"));
        }
    }
    let place_flags = usize::from(flags.contains_key("--park"))
        + usize::from(flags.contains_key("--summit"))
        + usize::from(home);
    if place_flags > 1 {
        return Err("give only one of --park, --summit and --home".into());
    }
    let mut db = open(db)?;
    let current = db.default_profile().map_err(|e| e.to_string())?;
    if flags.is_empty() && !home {
        return Ok(current.as_ref().map_or_else(
            || "no station profile; set one with --call".into(),
            describe,
        ));
    }
    let mut profile = match (current, flags.get("--call")) {
        (Some(profile), None) => profile,
        (Some(mut profile), Some(call)) => {
            profile.call = Callsign::parse(call).map_err(|e| e.to_string())?;
            profile
        }
        (None, Some(call)) => {
            StationProfile::new(Callsign::parse(call).map_err(|e| e.to_string())?)
        }
        (None, None) => return Err("there is no station profile yet; give --call".into()),
    };
    let text = |value: &str| (!value.is_empty()).then(|| value.to_string());
    if let Some(op) = flags.get("--operator") {
        profile.operator = if op.is_empty() {
            None
        } else {
            Some(Callsign::parse(op).map_err(|e| e.to_string())?)
        };
    }
    if let Some(grid) = flags.get("--grid") {
        profile.grid = if grid.is_empty() {
            None
        } else {
            Some(Grid::parse(grid).map_err(|e| e.to_string())?)
        };
    }
    if let Some(power) = flags.get("--power") {
        profile.power_w = match power.parse::<f64>() {
            Ok(w) if w.is_finite() && w > 0.0 => Some(w),
            _ if power.is_empty() => None,
            _ => return Err(format!("--power must be watts above zero, not {power}")),
        };
    }
    if let Some(antenna) = flags.get("--antenna") {
        profile.antenna = text(antenna);
    }
    if let Some(rig) = flags.get("--rig") {
        profile.rig = text(rig);
    }
    if let Some(parks) = flags.get("--park") {
        let refs = parks
            .split(',')
            .map(|p| ParkRef::parse(p).map(|r| r.as_str().to_string()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        profile.my_sig = Some("POTA".into());
        profile.my_sig_info = Some(refs.join(","));
    }
    if let Some(summit) = flags.get("--summit") {
        let summit = SummitRef::parse(summit).map_err(|e| e.to_string())?;
        profile.my_sig = Some("SOTA".into());
        profile.my_sig_info = Some(summit.as_str().to_string());
    }
    if home {
        profile.my_sig = None;
        profile.my_sig_info = None;
    }
    profile.is_default = true;
    let id = db.save_profile(&profile).map_err(|e| e.to_string())?;
    profile.id = Some(id);
    Ok(format!("saved\n{}", describe(&profile)))
}

fn describe(profile: &StationProfile) -> String {
    let mut lines = vec![format!("call      {}", profile.call)];
    if let Some(op) = &profile.operator {
        lines.push(format!("operator  {op}"));
    }
    if let Some(grid) = &profile.grid {
        lines.push(format!("grid      {}", grid.as_str()));
    }
    if let Some(w) = profile.power_w {
        lines.push(format!("power     {w} W"));
    }
    if let Some(antenna) = &profile.antenna {
        lines.push(format!("antenna   {antenna}"));
    }
    if let Some(rig) = &profile.rig {
        lines.push(format!("rig       {rig}"));
    }
    match (profile.my_sig.as_deref(), profile.my_sig_info.as_deref()) {
        (Some(sig), Some(info)) => lines.push(format!("activity  {sig} {info}")),
        _ => lines.push("activity  home".into()),
    }
    lines.join("\n")
}

#[derive(Clone, Copy)]
enum Catalog {
    Parks,
    Summits,
}

impl Catalog {
    fn usage(self) -> &'static str {
        match self {
            Catalog::Parks => PARKS_USAGE,
            Catalog::Summits => SUMMITS_USAGE,
        }
    }

    /// Header names accepted for the reference, name and detail columns,
    /// in order of preference, compared without case.
    fn columns(self) -> [&'static [&'static str]; 3] {
        match self {
            Catalog::Parks => [&["reference"], &["name"], &["locationDesc", "location"]],
            Catalog::Summits => [
                &["SummitCode", "reference"],
                &["SummitName", "name"],
                &["RegionName", "region", "AssociationName"],
            ],
        }
    }
}

pub fn parks(args: Vec<String>) -> Result<String, String> {
    catalog(Catalog::Parks, args)
}

pub fn summits(args: Vec<String>) -> Result<String, String> {
    catalog(Catalog::Summits, args)
}

fn catalog(kind: Catalog, args: Vec<String>) -> Result<String, String> {
    match args.as_slice() {
        [verb, db, file] if verb == "import" => import(kind, db, file),
        [verb, db, query @ ..] if verb == "search" && !query.is_empty() => {
            let db = open(db)?;
            let query = query.join(" ");
            let hits = match kind {
                Catalog::Parks => db.search_parks(&query, SEARCH_LIMIT),
                Catalog::Summits => db.search_summits(&query, SEARCH_LIMIT),
            }
            .map_err(|e| e.to_string())?;
            if hits.is_empty() {
                return Ok("no matches".into());
            }
            Ok(hits.iter().map(place).collect::<Vec<_>>().join("\n"))
        }
        _ => Err(kind.usage().into()),
    }
}

fn place(p: &CatalogPlace) -> String {
    format!("{:<12} {}  ({})", p.reference, p.name, p.detail).replace("  ()", "")
}

fn import(kind: Catalog, db: &str, file: &str) -> Result<String, String> {
    let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let rows = parse_csv(&text);
    let [ref_names, name_names, detail_names] = kind.columns();
    let find = |header: &[String], names: &[&str]| {
        names.iter().find_map(|want| {
            header
                .iter()
                .position(|h| h.trim().eq_ignore_ascii_case(want))
        })
    };
    // Some lists open with a title line, so the header is the first row
    // that names a reference column.
    let (header_at, header) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| find(row, ref_names).is_some())
        .ok_or_else(|| format!("{file}: no header with a {} column", ref_names.join(" or ")))?;
    let ref_col = find(header, ref_names).unwrap_or_default();
    let name_col = find(header, name_names)
        .ok_or_else(|| format!("{file}: no {} column", name_names.join(" or ")))?;
    let detail_col = find(header, detail_names);
    let cell = |row: &[String], col: usize| row.get(col).map_or("", |v| v.trim()).to_string();
    let mut errors = Vec::new();
    let mut parks = Vec::new();
    let mut summits = Vec::new();
    for (index, row) in rows.iter().enumerate().skip(header_at + 1) {
        if row.iter().all(|v| v.trim().is_empty()) {
            continue;
        }
        let reference = cell(row, ref_col);
        let name = cell(row, name_col);
        let detail = detail_col.map(|c| cell(row, c)).unwrap_or_default();
        let line = index + 1;
        match kind {
            Catalog::Parks => match ParkRef::parse(&reference) {
                Ok(r) => parks.push((r, name, detail)),
                Err(e) => errors.push(format!("line {line}: {e}")),
            },
            Catalog::Summits => match SummitRef::parse(&reference) {
                Ok(r) => summits.push((r, name, detail)),
                Err(e) => errors.push(format!("line {line}: {e}")),
            },
        }
    }
    let mut db = open(db)?;
    let written = match kind {
        Catalog::Parks => db.import_parks(&parks),
        Catalog::Summits => db.import_summits(&summits),
    }
    .map_err(|e| e.to_string())?;
    let noun = match kind {
        Catalog::Parks => "parks",
        Catalog::Summits => "summits",
    };
    let mut out = format!("imported {written} {noun} from {file}");
    if !errors.is_empty() {
        out.push_str(&format!(
            "; skipped {} rows without a valid reference",
            errors.len()
        ));
        for line in errors.iter().take(SHOWN_ERRORS) {
            out.push_str("\n  ");
            out.push_str(line);
        }
        if errors.len() > SHOWN_ERRORS {
            out.push_str(&format!("\n  and {} more", errors.len() - SHOWN_ERRORS));
        }
    }
    Ok(out)
}

/// Rows of an RFC 4180 CSV file: quoted fields may hold commas, line
/// breaks and doubled quotes. A byte order mark is dropped.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quoted, ch) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, _) => field.push(ch),
            (false, '"') if field.is_empty() => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, _) => field.push(ch),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::parse_csv;

    #[test]
    fn csv_keeps_quoted_commas_quotes_and_line_breaks() {
        let rows = parse_csv("\u{feff}a,b\r\n\"x, y\",\"say \"\"hi\"\"\"\n\"two\nlines\",z");
        assert_eq!(
            rows,
            [
                vec!["a".to_string(), "b".into()],
                vec!["x, y".into(), "say \"hi\"".into()],
                vec!["two\nlines".into(), "z".into()],
            ]
        );
    }
}
