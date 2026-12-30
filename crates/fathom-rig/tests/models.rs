// SPDX-License-Identifier: GPL-2.0-or-later

//! Hamlib model lists across releases, the search used by model pickers,
//! and, when rigctld is installed, its real `-l` list.

use fathom_rig::rigctld::find_rigctld;
use fathom_rig::{list_models, parse_model_list, search_models};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()
}

#[test]
fn model_list_from_hamlib_4_5() {
    let models = parse_model_list(&fixture("rigctl-list-4.5.txt"));
    assert_eq!(models.len(), 12);
    let ic7300 = models.iter().find(|row| row.id == 3073).unwrap();
    assert_eq!(
        (ic7300.maker.as_str(), ic7300.model.as_str()),
        ("Icom", "IC-7300")
    );
    assert_eq!(ic7300.version, "20230109.10");
    assert_eq!(ic7300.status, "Stable");
    let field = models.iter().find(|row| row.id == 1025).unwrap();
    assert_eq!(field.model, "MARK-V Field FT-1000MP");
    let novfo = models.iter().find(|row| row.id == 6).unwrap();
    assert_eq!(novfo.model, "Dummy No VFO");
    // "(null)" in the macro column.
    let tmd710 = models.iter().find(|row| row.id == 2034).unwrap();
    assert_eq!(tmd710.model, "TM-D710(G)");
    assert_eq!(tmd710.status, "Stable");
    let adat = models.iter().find(|row| row.id == 29001).unwrap();
    assert_eq!(adat.maker, "ADAT www.adat.ch");
    assert_eq!(adat.model, "ADT-200A");
}

#[test]
fn model_list_from_hamlib_3_without_a_macro_column() {
    let models = parse_model_list(&fixture("rigctl-list-3.3.txt"));
    assert_eq!(
        models.iter().map(|row| row.id).collect::<Vec<_>>(),
        [1, 2, 1004, 2014, 3073, 25016]
    );
    let ic7300 = models.iter().find(|row| row.id == 3073).unwrap();
    assert_eq!(ic7300.status, "Untested");
    assert_eq!(ic7300.version, "0.7.1");
    let elektor = models.iter().find(|row| row.id == 25016).unwrap();
    assert_eq!(elektor.model, "Elektor 3/04");
}

#[test]
fn model_list_from_hamlib_1_2_with_windows_line_ends() {
    let models = parse_model_list(&fixture("rigctl-list-1.2.txt"));
    assert_eq!(models.len(), 3);
    let pro3 = models.iter().find(|row| row.id == 370).unwrap();
    assert_eq!(
        (
            pro3.maker.as_str(),
            pro3.model.as_str(),
            pro3.status.as_str()
        ),
        ("Icom", "IC-756PROIII", "Buggy")
    );
}

#[test]
fn model_list_survives_rows_out_of_line_and_chatter() {
    let models = parse_model_list(&fixture("rigctl-list-wide.txt"));
    assert_eq!(
        models.iter().map(|row| row.id).collect::<Vec<_>>(),
        [1, 9999, 10001]
    );
    let long = models.iter().find(|row| row.id == 9999).unwrap();
    assert_eq!(long.status, "Beta");
    assert_eq!(long.version, "20250101.0");
    assert_eq!(
        (long.maker.as_str(), long.model.as_str()),
        ("Long Maker Name", "A Model Name That Runs Past Its Column")
    );
    let gap = models.iter().find(|row| row.id == 10001).unwrap();
    assert_eq!(
        (gap.maker.as_str(), gap.model.as_str(), gap.status.as_str()),
        ("Maker", "Model With  Two Gaps", "New")
    );
}

#[test]
fn search_matches_every_word_ignoring_punctuation() {
    let models = parse_model_list(&fixture("rigctl-list-4.5.txt"));
    let ids = |query: &str| {
        search_models(&models, query)
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids("ic7300"), [3073]);
    assert_eq!(ids("icom IC-7300"), [3073]);
    assert_eq!(ids("3073"), [3073]);
    assert!(ids("dummy").contains(&1) && ids("dummy").contains(&6));
    assert!(ids("no such radio").is_empty());
    assert_eq!(ids("").len(), models.len());
}

/// Skipped where rigctld is not installed.
#[test]
fn installed_rigctld_lists_the_dummy_radio() {
    let Ok(program) = find_rigctld("") else {
        return;
    };
    let models = list_models(&program).unwrap();
    let dummy = models.iter().find(|row| row.id == 1).unwrap();
    assert_eq!(
        (dummy.maker.as_str(), dummy.model.as_str()),
        ("Hamlib", "Dummy")
    );
}
