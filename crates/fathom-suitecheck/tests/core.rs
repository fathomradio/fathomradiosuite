// SPDX-License-Identifier: GPL-2.0-or-later

//! The core scenarios, each on its own fake radio and station.

use std::path::Path;

fn helper() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_fathom-suitecheck"))
}

#[test]
fn passive_station_sends_no_ptt() {
    let notes = fathom_suitecheck::passive_station_sends_no_ptt().unwrap();
    assert!(notes.iter().any(|n| n.contains(": 0")), "{notes:?}");
}

#[test]
fn lease_keys_through_cat() {
    fathom_suitecheck::lease_keys_through_cat().unwrap();
}

#[test]
fn watchdog_unkeys() {
    fathom_suitecheck::watchdog_unkeys().unwrap();
}

#[test]
fn owner_crash_unkeys() {
    fathom_suitecheck::owner_crash_unkeys(helper()).unwrap();
}

#[test]
fn stalled_cat_recovers() {
    fathom_suitecheck::stalled_cat_recovers().unwrap();
}

#[test]
fn cat_reconnects() {
    fathom_suitecheck::cat_reconnects().unwrap();
}
