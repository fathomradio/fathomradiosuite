//! The same elements in each form that is read.

use fathomsatellite_core::{import_elements, import_omm_json};

const CSV: &str = "OBJECT_NAME,OBJECT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,EPHEMERIS_TYPE,CLASSIFICATION_TYPE,NORAD_CAT_ID,ELEMENT_SET_NO,REV_AT_EPOCH,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\r
\"MADE UP, \"\"ONE\"\"\",2026-001A,2026-12-20T07:04:25.815072,14.53701149,.0012415,97.9845,11.4567,131.8563,239.3613,0,U,101098,999,38409,.10208E-3,-.3E-6,0\r
";

fn json() -> String {
    r#"[{"OBJECT_NAME":"MADE UP, \"ONE\"","OBJECT_ID":"2026-001A","EPOCH":"2026-12-20T07:04:25.815072","MEAN_MOTION":14.53701149,"ECCENTRICITY":0.0012415,"INCLINATION":97.9845,"RA_OF_ASC_NODE":11.4567,"ARG_OF_PERICENTER":131.8563,"MEAN_ANOMALY":239.3613,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":101098,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":38409,"BSTAR":0.00010208,"MEAN_MOTION_DOT":-3.0e-7,"MEAN_MOTION_DDOT":0}]"#.into()
}

#[test]
fn csv_and_json_give_the_same_record() {
    let csv = import_elements(CSV, "a", 1);
    let json = import_omm_json(&json(), "b", 2);
    assert!(csv.rejected.is_empty(), "{:?}", csv.rejected);
    let (a, b) = (&csv.sets[0], &json.sets[0]);
    assert_eq!(a.name(), Some("MADE UP, \"ONE\""));
    assert_eq!(a.catalog_id(), 101_098);
    assert_eq!(a.digest(), b.digest());
}

#[test]
fn a_bad_csv_line_is_named_and_the_rest_is_kept() {
    let good = CSV.lines().nth(1).unwrap();
    let text = format!("{CSV}1,2,3\n{}\n{good}\n", good.replace("97.9845", "north"));
    let read = import_elements(&text, "a", 1);
    assert_eq!(read.sets.len(), 2);
    let lines: Vec<_> = read.rejected.iter().map(|r| r.line).collect();
    assert_eq!(lines, [3, 4]);
    assert!(import_elements("No GP data found", "a", 1).sets.is_empty());
}

#[test]
fn a_list_of_tle_sets_is_read_and_large_catalog_numbers_too() {
    let tle = include_str!("../../../examples/iss-2008.tle");
    let l: Vec<&str> = tle.lines().collect();
    // Numbers past 99999 begin with a letter. The checksum counts digits only.
    let wide = |line: &str| {
        let body = format!("{}A5544{}", &line[..2], &line[7..68]);
        let sum: u32 = body
            .chars()
            .map(|c| {
                if c == '-' {
                    1
                } else {
                    c.to_digit(10).unwrap_or(0)
                }
            })
            .sum();
        format!("{body}{}", sum % 10)
    };
    let list = serde_json::json!([
        {"tle0": format!("0 {}", l[0]), "tle1": l[1], "tle2": l[2], "norad_cat_id": 25544},
        {"tle0": "0 WIDE", "tle1": wide(l[1]), "tle2": wide(l[2]), "norad_cat_id": 105_544},
        {"tle0": "0 TWO\n1 LINES", "tle1": null, "tle2": l[2]},
    ]);
    let read = import_elements(&list.to_string(), "a", 1);
    let ids: Vec<_> = read.sets.iter().map(|s| s.catalog_id()).collect();
    assert_eq!(ids, [25544, 105_544]);
    assert_eq!(read.sets[0].name(), Some(l[0].trim()));
    assert!(!read.rejected.is_empty());
}

#[test]
fn a_line_without_its_checksum_is_refused_and_the_rest_is_kept() {
    let tle = include_str!("../../../examples/iss-2008.tle");
    let cut = tle.trim_end();
    let cut = format!("{}-\n{tle}", &cut[..cut.len() - 1]);
    let read = import_elements(&cut, "a", 1);
    assert_eq!((read.sets.len(), read.rejected.len()), (1, 1));
}
