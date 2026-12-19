//! Station profiles and the offline park and summit catalogs, through the
//! real binary with no network. The catalog files are short samples written
//! here, with made-up names.

use std::path::PathBuf;
use std::process::{Command, Output};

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

fn err(args: &[&str]) -> String {
    let out = run(args);
    assert!(!out.status.success(), "{args:?} should fail");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn a_profile_is_set_changed_and_shown() {
    let dir = scratch("profile");
    let db = dir.join("log.sqlite");
    let db = db.to_str().unwrap();

    assert!(ok(&["profile", db]).contains("no station profile"));
    assert!(err(&["profile", db, "--grid", "FN31"]).contains("give --call"));

    let saved = ok(&[
        "profile",
        db,
        "--call",
        "N0CALL",
        "--grid",
        "FN31",
        "--power",
        "5",
        "--antenna",
        "End-fed wire",
    ]);
    assert!(saved.contains("call      N0CALL"), "{saved}");
    assert!(saved.contains("activity  home"), "{saved}");

    // Options not given keep their values.
    let park = ok(&["profile", db, "--park", "k-0001,K-0002"]);
    assert!(
        park.contains("grid      FN31") && park.contains("power     5 W"),
        "{park}"
    );
    assert!(park.contains("activity  POTA K-0001,K-0002"), "{park}");
    let summit = ok(&["profile", db, "--summit", "W1/HA-001"]);
    assert!(summit.contains("activity  SOTA W1/HA-001"), "{summit}");
    assert!(ok(&["profile", db, "--home"]).contains("activity  home"));

    let shown = ok(&["profile", db]);
    assert!(shown.contains("antenna   End-fed wire"), "{shown}");
    assert!(err(&["profile", db, "--park", "K-0001", "--home"]).contains("only one"));
    assert!(!err(&["profile", db, "--grid", "XX99ZZ"]).is_empty());
    assert!(err(&["profile", db, "--power", "-3"]).contains("watts"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn park_and_summit_catalogs_import_and_search() {
    let dir = scratch("catalog");
    let db = dir.join("log.sqlite");
    let db = db.to_str().unwrap();

    let parks = dir.join("parks.csv");
    std::fs::write(
        &parks,
        "\u{feff}\"reference\",\"name\",\"active\",\"locationDesc\"\r\n\
         \"K-0001\",\"Example Lake State Park\",\"1\",\"US-ME\"\r\n\
         \"K-0002\",\"Harbor, Point and Dunes\",\"1\",\"US-NH\"\r\n\
         \"not a park\",\"Nowhere\",\"0\",\"\"\r\n\
         \r\n",
    )
    .unwrap();
    let parks = parks.to_str().unwrap();
    let said = ok(&["parks", "import", db, parks]);
    assert!(said.contains("imported 2 parks"), "{said}");
    assert!(
        said.contains("skipped 1 rows") && said.contains("line 4"),
        "{said}"
    );
    // A second import replaces, it does not duplicate.
    assert!(ok(&["parks", "import", db, parks]).contains("imported 2 parks"));
    let hit = ok(&["parks", "search", db, "dunes"]);
    assert_eq!(hit.lines().count(), 1, "{hit}");
    assert!(
        hit.contains("K-0002") && hit.contains("Harbor, Point and Dunes"),
        "{hit}"
    );
    assert!(ok(&["parks", "search", db, "US-ME"]).contains("K-0001"));
    assert!(ok(&["parks", "search", db, "volcano"]).contains("no matches"));

    // Summit lists open with a title line before the header.
    let summits = dir.join("summits.csv");
    std::fs::write(
        &summits,
        "Summits list sample\n\
         SummitCode,AssociationName,RegionName,SummitName,AltM\n\
         W1/HA-001,Example Association,Highlands,Example Peak,1200\n\
         W1/HA-002,Example Association,Highlands,Second Hill,900\n",
    )
    .unwrap();
    let said = ok(&["summits", "import", db, summits.to_str().unwrap()]);
    assert!(said.contains("imported 2 summits"), "{said}");
    let hit = ok(&["summits", "search", db, "peak"]);
    assert!(
        hit.contains("W1/HA-001") && hit.contains("Highlands"),
        "{hit}"
    );

    let no_header = dir.join("bad.csv");
    std::fs::write(&no_header, "code,title\nK-0003,Somewhere\n").unwrap();
    assert!(err(&["parks", "import", db, no_header.to_str().unwrap()]).contains("reference"));
    let _ = std::fs::remove_dir_all(dir);
}
