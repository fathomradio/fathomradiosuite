//! The Phase 1 acceptance test: a file of mixed standard,
//! application-defined and user-defined fields imports into a logbook file,
//! searches, imports again without duplicates, and exports with those
//! fields intact. Runs the real binary with no network.

use std::path::PathBuf;
use std::process::{Command, Output};

/// Two POTA contacts with both POTA field sets, an application-defined field
/// from another program and a user-defined field declared in the header.
const MIXED: &str = "Sample log written for this test
<ADIF_VER:5>3.1.4<PROGRAMID:7>Example<USERDEF1:8:N>RIG_TEMP<EOH>
<CALL:6>N0CALL<QSO_DATE:8>20261217<TIME_ON:6>194400<BAND:3>20M<MODE:2>CW<FREQ:9>14.025000\
<RST_SENT:3>599<RST_RCVD:3>579<GRID:4>FN31<SIG:4>POTA<SIG_INFO:6>K-0001<POTA_REF:6>K-0001\
<MY_SIG:4>POTA<MY_SIG_INFO:6>K-0002<MY_POTA_REF:6>K-0002<APP_EXAMPLE_LOGGER_NOTE:9>first one\
<RIG_TEMP:2>41<COMMENT:10>Nice signal<EOR>
<CALL:5>K1ABC<QSO_DATE:8>20261217<TIME_ON:6>195100<BAND:3>40M<MODE:3>SSB<FREQ:8>7.200000\
<RST_SENT:2>59<RST_RCVD:2>57<SIG:4>POTA<SIG_INFO:6>K-0003<POTA_REF:6>K-0003\
<APP_EXAMPLE_LOGGER_NOTE:6>second<RIG_TEMP:2>43<EOR>
";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fathomlogger-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomlogger"))
        .args(args)
        .output()
        .unwrap()
}

fn ok(args: &[&str]) -> String {
    let out = run(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// `(name, value)` pairs of one exported record, in order.
fn fields(record: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = record;
    while let Some(open) = rest.find('<') {
        let close = open + rest[open..].find('>').unwrap();
        let spec = &rest[open + 1..close];
        let mut parts = spec.split(':');
        let name = parts.next().unwrap().to_ascii_uppercase();
        let Some(len) = parts.next().and_then(|n| n.parse::<usize>().ok()) else {
            rest = &rest[close + 1..];
            continue;
        };
        out.push((name, rest[close + 1..close + 1 + len].to_string()));
        rest = &rest[close + 1 + len..];
    }
    out
}

#[test]
fn mixed_fields_import_search_and_export_intact() {
    let dir = scratch("logbook");
    let db = dir.join("log.sqlite");
    let db = db.to_str().unwrap();
    let source = dir.join("in.adi");
    std::fs::write(&source, MIXED).unwrap();
    let source = source.to_str().unwrap();

    let first = ok(&["import", db, source]);
    assert!(
        first.contains("imported 2 records") && first.contains("2 new"),
        "{first}"
    );
    // The same file again stores nothing new.
    let again = ok(&["import", db, source]);
    assert!(again.contains("0 new, 2 already stored"), "{again}");

    let park = ok(&["search", db, "K-0003"]);
    assert_eq!(park.lines().count(), 1, "{park}");
    assert!(
        park.contains("K1ABC") && park.contains("40M") && park.contains("SSB"),
        "{park}"
    );
    let all = ok(&["search", db]);
    assert_eq!(all.lines().count(), 2, "{all}");
    // Newest first.
    assert!(all.lines().next().unwrap().contains("K1ABC"), "{all}");
    assert!(ok(&["search", db, "W1AMXY"]).contains("no contacts"));

    let exported = dir.join("out.adi");
    let exported = exported.to_str().unwrap();
    let said = ok(&["export", db, exported]);
    assert!(said.contains("exported 2 contacts"), "{said}");
    let text = std::fs::read_to_string(exported).unwrap();
    let (header, body) = text.split_once("<EOH>").unwrap();
    // The user-defined field is declared again, so another program can read it.
    assert!(header.contains("<USERDEF1:8:N>RIG_TEMP"), "{header}");
    let records: Vec<_> = body
        .split("<EOR>")
        .map(fields)
        .filter(|r| !r.is_empty())
        .collect();
    assert_eq!(records.len(), 2);
    let (input_header, input_body) = MIXED.split_once("<EOH>").unwrap();
    assert!(input_header.contains("USERDEF1"));
    let originals: Vec<_> = input_body
        .split("<EOR>")
        .map(fields)
        .filter(|r| !r.is_empty())
        .collect();
    // Oldest first, and every field read in comes back with its value.
    for (original, written) in originals.iter().zip(&records) {
        for pair in original {
            assert!(written.contains(pair), "{pair:?} missing from {written:?}");
        }
    }

    // A second export refuses to replace the file unless asked.
    let refused = run(&["export", db, exported]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--force"));
    ok(&["export", db, exported, "--force"]);

    // The export imports back as the same two contacts.
    let back = ok(&["import", db, exported]);
    assert!(back.contains("0 new, 2 already stored"), "{back}");
    assert!(!back.contains("declaration"), "{back}");

    // A file that declares the same field differently keeps the first declaration.
    let other = dir.join("other.adi");
    std::fs::write(&other, "<USERDEF1:8:S>RIG_TEMP<EOH>").unwrap();
    let said = ok(&["import", db, other.to_str().unwrap()]);
    assert!(
        said.contains("kept the stored declaration of RIG_TEMP"),
        "{said}"
    );
    ok(&["export", db, exported, "--force"]);
    let text = std::fs::read_to_string(exported).unwrap();
    assert!(text.contains("<USERDEF1:8:N>RIG_TEMP"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_bad_record_leaves_the_logbook_unchanged() {
    let dir = scratch("logbook-bad");
    let db = dir.join("log.sqlite");
    let db = db.to_str().unwrap();
    let source = dir.join("bad.adi");
    std::fs::write(
        &source,
        "<EOH>\
         <CALL:6>N0CALL<QSO_DATE:8>20261217<TIME_ON:6>194400<BAND:3>20M<MODE:2>CW<EOR>\
         <CALL:5>K1ABC<QSO_DATE:8>20261317<TIME_ON:6>194400<BAND:3>20M<MODE:2>CW<EOR>",
    )
    .unwrap();
    let out = run(&["import", db, source.to_str().unwrap()]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("record 2") && err.contains("nothing was imported"),
        "{err}"
    );
    assert!(ok(&["search", db]).contains("no contacts"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A log as other programs write it: text in the older Windows code page,
/// lengths counted in characters, and values this log has no place for.
#[test]
fn a_log_of_another_program_comes_in_whole_and_goes_out_as_it_came() {
    let dir = scratch("logbook-other");
    let db = dir.join("log.sqlite");
    let db = db.to_str().unwrap();
    let start = "<QSO_DATE:8>20261217<TIME_ON:4>1944<BAND:3>20M<MODE:2>CW";
    let old = [
        b"Another program<EOH>\r\n<CALL:6>N0CALL<NAME:6>J\xfcrgen".as_slice(),
        start.as_bytes(),
        b"<STATE:2>13<GRIDSQUARE:8>FN31PR12<OPERATOR:3>Sam<EOR>\r\n",
    ]
    .concat();
    let counted = format!("<EOH><CALL:5>K1ABC<NAME:6>J\u{fc}rgen{start}<EOR>");
    for (name, bytes) in [("old.adi", old), ("counted.adi", counted.into_bytes())] {
        let file = dir.join(name);
        std::fs::write(&file, bytes).unwrap();
        let said = ok(&["import", db, file.to_str().unwrap()]);
        assert!(said.contains("1 new"), "{said}");
    }
    let out = dir.join("out.adi");
    ok(&["export", db, out.to_str().unwrap()]);
    let text = std::fs::read_to_string(out).unwrap();
    assert_eq!(text.matches("<NAME:7>J\u{fc}rgen").count(), 2, "{text}");
    for kept in ["<STATE:2>13", "<GRIDSQUARE:8>FN31PR12", "<OPERATOR:3>Sam"] {
        assert!(text.contains(kept), "{kept} in {text}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
