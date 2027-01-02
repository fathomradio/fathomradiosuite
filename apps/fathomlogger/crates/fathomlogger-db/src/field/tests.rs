use super::*;
use fathomlogger_core::{Callsign, LogbookStore, UtcDate, UtcTime};

const KEY: ActivationKey = [7; 32];

fn contact(n: u8) -> Qso {
    let mut qso = Qso::new(
        Callsign::parse("N0CALL").unwrap(),
        UtcDate::parse_adif("20261217").unwrap(),
        UtcTime::parse_adif("194400").unwrap(),
    );
    qso.comment = Some(format!("contact {n}"));
    qso
}

fn log() -> SqliteLogbook {
    SqliteLogbook::open_in_memory().unwrap()
}

fn row(db: &SqliteLogbook, event: u8) -> QsoId {
    QsoId(
        db.conn
            .query_row(
                "SELECT qso_id FROM qso_creations WHERE event_id = ?1",
                [[event; 16]],
                |r| r.get(0),
            )
            .unwrap(),
    )
}

/// `None` when deleted.
fn comment(db: &SqliteLogbook, event: u8) -> Option<String> {
    db.get_qso(row(db, event))
        .unwrap()
        .map(|q| q.comment.unwrap())
}

fn edit(db: &mut SqliteLogbook, event: u8, text: &str) {
    let id = row(db, event);
    let mut qso = db.get_qso(id).unwrap().unwrap();
    qso.comment = Some(text.into());
    db.change_qsos(&[QsoChange::Update(id, Box::new(qso))])
        .unwrap();
}

fn delete(db: &mut SqliteLogbook, event: u8) {
    let id = row(db, event);
    db.change_qsos(&[QsoChange::Delete(id)]).unwrap();
}

fn send(from: &mut SqliteLogbook, to: &mut SqliteLogbook) -> FieldImport {
    let data = from.export_field(&KEY).unwrap();
    to.import_field(&KEY, &data).unwrap()
}

fn verified(a: &mut SqliteLogbook, b: &mut SqliteLogbook) {
    let data = a.export_field(&KEY).unwrap();
    b.verify_field(&KEY, &data).unwrap();
    let data = b.export_field(&KEY).unwrap();
    a.verify_field(&KEY, &data).unwrap();
}

fn pair() -> (SqliteLogbook, SqliteLogbook) {
    let (mut a, mut b) = (log(), log());
    a.save_field(&KEY, [1; 16], contact(1)).unwrap();
    send(&mut a, &mut b);
    (a, b)
}

fn seal(plain: &[u8]) -> Vec<u8> {
    let nonce = [3; 24];
    let mut data = nonce.to_vec();
    data.extend(
        XChaCha20Poly1305::new(&KEY.into())
            .encrypt(&XNonce::from(nonce), plain)
            .unwrap(),
    );
    data
}

#[test]
fn an_edit_a_deletion_and_a_restore_reach_the_other_log() {
    let (mut a, mut b) = pair();
    edit(&mut a, 1, "fixed typo");
    edit(&mut a, 1, "fixed again");
    assert_eq!(send(&mut a, &mut b).updated, 1);
    assert_eq!(comment(&b, 1).unwrap(), "fixed again");
    verified(&mut a, &mut b);

    delete(&mut b, 1);
    assert_eq!(send(&mut b, &mut a).updated, 1);
    assert_eq!(comment(&a, 1), None);
    verified(&mut a, &mut b);

    let id = row(&a, 1);
    a.change_qsos(&[QsoChange::Restore(id)]).unwrap();
    send(&mut a, &mut b);
    assert_eq!(comment(&b, 1).unwrap(), "fixed again");
    verified(&mut a, &mut b);
    // The receiving log keeps its own record of what changed.
    let id = row(&b, 1);
    assert_eq!(b.revisions(id).unwrap().len(), 3);
}

#[test]
fn an_old_bundle_never_undoes_a_newer_edit_or_deletion() {
    let (mut a, mut b) = pair();
    let old = a.export_field(&KEY).unwrap();
    edit(&mut a, 1, "newer");
    let newer = a.export_field(&KEY).unwrap();
    delete(&mut a, 1);
    // Latest first, then the two it overtook, twice.
    send(&mut a, &mut b);
    for _ in 0..2 {
        for data in [&newer, &old] {
            let done = b.import_field(&KEY, data).unwrap();
            assert_eq!((done.unchanged, done.updated, done.conflicts), (1, 0, 0));
        }
    }
    assert_eq!(comment(&b, 1), None);
    verified(&mut a, &mut b);
}

#[test]
fn competing_edits_stay_visible_on_both_logs_until_one_is_chosen() {
    let (mut a, mut b) = pair();
    a.save_field(&KEY, [2; 16], contact(2)).unwrap();
    edit(&mut a, 1, "from A");
    edit(&mut b, 1, "from B");
    // The rest of the bundle still arrives.
    let done = send(&mut a, &mut b);
    assert_eq!((done.added, done.updated, done.conflicts), (1, 0, 1));
    assert_eq!(send(&mut b, &mut a).conflicts, 1);
    // Each log keeps showing its own edit, and neither verifies.
    assert_eq!(comment(&a, 1).unwrap(), "from A");
    assert_eq!(comment(&b, 1).unwrap(), "from B");
    let data = a.export_field(&KEY).unwrap();
    assert!(b.check_field(&KEY, &data).unwrap().same());
    assert!(b.verify_field(&KEY, &data).is_err());
    for db in [&mut a, &mut b] {
        let open = db.field_conflicts(&KEY).unwrap();
        assert_eq!(open.len(), 1);
        let mut texts: Vec<_> = open[0]
            .choices
            .iter()
            .map(|c| c.qso.comment.clone().unwrap())
            .collect();
        assert!(open[0].choices[0].shown && !open[0].choices[1].shown);
        texts.sort();
        assert_eq!(texts, ["from A", "from B"]);
    }

    let open = a.field_conflicts(&KEY).unwrap().remove(0);
    assert!(a.resolve_field(&KEY, &open.event, &[0; 32]).is_err());
    a.resolve_field(&KEY, &open.event, &open.choices[1].version)
        .unwrap();
    assert_eq!(comment(&a, 1).unwrap(), "from B");
    assert!(a
        .resolve_field(&KEY, &open.event, &open.choices[1].version)
        .is_err());
    send(&mut a, &mut b);
    assert!(b.field_conflicts(&KEY).unwrap().is_empty());
    verified(&mut a, &mut b);
}

#[test]
fn a_deletion_against_an_edit_is_a_conflict_not_a_loss() {
    let (mut a, mut b) = pair();
    delete(&mut a, 1);
    edit(&mut b, 1, "still wanted");
    assert_eq!(send(&mut a, &mut b).conflicts, 1);
    assert_eq!(comment(&b, 1).unwrap(), "still wanted");
    send(&mut b, &mut a);
    assert_eq!(comment(&a, 1), None);
    let open = a.field_conflicts(&KEY).unwrap().remove(0);
    assert!(open.choices[0].deleted && !open.choices[1].deleted);
    a.resolve_field(&KEY, &open.event, &open.choices[1].version)
        .unwrap();
    assert_eq!(comment(&a, 1).unwrap(), "still wanted");
    send(&mut a, &mut b);
    verified(&mut a, &mut b);
}

#[test]
fn the_same_change_on_both_logs_is_no_conflict() {
    let (mut a, mut b) = pair();
    edit(&mut a, 1, "same fix");
    edit(&mut b, 1, "same fix");
    send(&mut a, &mut b);
    send(&mut b, &mut a);
    verified(&mut a, &mut b);
    // A later edit replaces both.
    edit(&mut a, 1, "later");
    send(&mut a, &mut b);
    assert_eq!(comment(&b, 1).unwrap(), "later");
    delete(&mut a, 1);
    delete(&mut b, 1);
    send(&mut a, &mut b);
    send(&mut b, &mut a);
    verified(&mut a, &mut b);
}

#[test]
fn a_different_resolution_on_each_log_surfaces_again() {
    let (mut a, mut b) = pair();
    edit(&mut a, 1, "from A");
    edit(&mut b, 1, "from B");
    send(&mut a, &mut b);
    send(&mut b, &mut a);
    for db in [&mut a, &mut b] {
        let open = db.field_conflicts(&KEY).unwrap().remove(0);
        db.resolve_field(&KEY, &open.event, &open.choices[0].version)
            .unwrap();
    }
    assert_eq!(send(&mut a, &mut b).conflicts, 1);
    let open = b.field_conflicts(&KEY).unwrap().remove(0);
    b.resolve_field(&KEY, &open.event, &open.choices[1].version)
        .unwrap();
    send(&mut b, &mut a);
    assert_eq!(comment(&a, 1).unwrap(), "from A");
    verified(&mut a, &mut b);
}

#[test]
fn a_restored_backup_is_found_and_repaired_by_comparing_contacts() {
    let (mut a, mut b) = pair();
    let backup = a.export_field(&KEY).unwrap();
    b.save_field(&KEY, [2; 16], contact(2)).unwrap();
    edit(&mut b, 1, "after the backup");
    let current = b.export_field(&KEY).unwrap();
    let mut restored = log();
    restored.import_field(&KEY, &backup).unwrap();
    let c = restored.check_field(&KEY, &current).unwrap();
    assert_eq!((c.missing, c.different, c.local_only), (1, 1, 0));
    // The restored log is edited before anyone notices: still no loss.
    edit(&mut restored, 1, "typed on the old copy");
    let done = restored.import_field(&KEY, &current).unwrap();
    assert_eq!((done.added, done.conflicts), (1, 1));
    let open = restored.field_conflicts(&KEY).unwrap().remove(0);
    restored
        .resolve_field(&KEY, &open.event, &open.choices[1].version)
        .unwrap();
    send(&mut restored, &mut b);
    assert_eq!(comment(&b, 1).unwrap(), "after the backup");
    verified(&mut restored, &mut b);
}

#[test]
fn equal_totals_with_different_contacts_do_not_verify() {
    let (mut a, mut b) = (log(), log());
    a.save_field(&KEY, [1; 16], contact(1)).unwrap();
    b.save_field(&KEY, [2; 16], contact(2)).unwrap();
    let data = a.export_field(&KEY).unwrap();
    let c = b.check_field(&KEY, &data).unwrap();
    assert_eq!((c.missing, c.local_only, c.same()), (1, 1, false));
    send(&mut a, &mut b);
    send(&mut b, &mut a);
    verified(&mut a, &mut b);
    assert_eq!(a.contacts().unwrap().len(), 2);
}

#[test]
fn a_full_disk_reports_failure_and_the_same_entry_saves_later() {
    let mut db = log();
    let pages: i64 = db
        .conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    db.conn
        .query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        .unwrap();
    let mut qso = contact(1);
    qso.comment = Some("x".repeat(20_000));
    assert!(db.save_field(&KEY, [1; 16], qso.clone()).is_err());
    assert!(db.contacts().unwrap().is_empty());
    db.conn
        .query_row("PRAGMA max_page_count = 100000", [], |_| Ok(()))
        .unwrap();
    let id = db.save_field(&KEY, [1; 16], qso.clone()).unwrap();
    assert_eq!(db.save_field(&KEY, [1; 16], qso).unwrap(), id);
    assert_eq!(db.contacts().unwrap().len(), 1);
}

#[test]
fn an_import_that_fails_part_way_changes_nothing_and_can_be_repeated() {
    let (mut a, mut b) = pair();
    edit(&mut a, 1, "edited");
    a.save_field(&KEY, [2; 16], contact(2)).unwrap();
    let data = a.export_field(&KEY).unwrap();
    b.conn
        .execute_batch(
            "CREATE TEMP TRIGGER stop BEFORE INSERT ON field_heads
             WHEN new.event_id = x'02020202020202020202020202020202'
             BEGIN SELECT RAISE(ABORT, 'stopped'); END;",
        )
        .unwrap();
    assert!(b.import_field(&KEY, &data).is_err());
    assert_eq!(comment(&b, 1).unwrap(), "contact 1");
    assert_eq!(b.contacts().unwrap().len(), 1);
    b.conn.execute_batch("DROP TRIGGER stop").unwrap();
    let done = b.import_field(&KEY, &data).unwrap();
    assert_eq!((done.added, done.updated), (1, 1));
    verified(&mut a, &mut b);
}

#[test]
fn a_retried_save_finds_the_contact_after_an_edit() {
    let (mut a, _) = pair();
    let id = row(&a, 1);
    edit(&mut a, 1, "edited");
    assert_eq!(a.save_field(&KEY, [1; 16], contact(1)).unwrap(), id);
    assert!(a.save_field(&KEY, [1; 16], contact(9)).is_err());
    assert_eq!(comment(&a, 1).unwrap(), "edited");
}

#[test]
fn a_log_and_bundle_from_before_versions_join_in() {
    let (mut a, mut b) = pair();
    // As an older release left it: contacts and revisions, no versions.
    edit(&mut a, 1, "edited before upgrading");
    a.conn
        .execute_batch("DELETE FROM field_heads; DELETE FROM field_versions;")
        .unwrap();
    let done = send(&mut a, &mut b);
    assert_eq!((done.updated, done.conflicts), (1, 0));
    verified(&mut a, &mut b);

    let first = serde_json::json!({
        "version": 1,
        "records": [
            {"event": ([1u8; 16]), "qso": contact(1)},
            {"event": ([2u8; 16]), "qso": contact(2)},
        ],
    });
    let data = seal(first.to_string().as_bytes());
    let done = b.import_field(&KEY, &data).unwrap();
    assert_eq!((done.added, done.unchanged, done.conflicts), (1, 1, 0));
    assert_eq!(comment(&b, 1).unwrap(), "edited before upgrading");
}

#[test]
fn malformed_histories_are_refused() {
    let root = Version::new(BTreeSet::new(), false, &contact(1)).unwrap();
    let id = root.id(&[1; 16]);
    let child = Version::new(BTreeSet::from([id]), true, &contact(1)).unwrap();
    let snapshot = |records| {
        seal(
            &serde_json::to_vec(&Snapshot {
                version: 2,
                records,
            })
            .unwrap(),
        )
    };
    let record = |event, versions| Record { event, versions };
    let mut repeated = child.clone();
    repeated.parents = vec![id, id];
    let mut with_row = contact(1);
    with_row.id = Some(QsoId(4));
    let mut numbered = root.clone();
    numbered.qso = serde_json::to_string(&with_row).unwrap();
    let mut db = log();
    for bad in [
        snapshot(vec![record([1; 16], vec![child.clone()])]),
        snapshot(vec![record([1; 16], vec![])]),
        // A history moved to another contact no longer links up.
        snapshot(vec![record([2; 16], vec![root.clone(), child.clone()])]),
        snapshot(vec![record([1; 16], vec![root.clone(), repeated])]),
        snapshot(vec![record([1; 16], vec![numbered])]),
        snapshot(vec![
            record([1; 16], vec![root.clone()]),
            record([1; 16], vec![root.clone()]),
        ]),
        seal(br#"{"version":3,"records":[]}"#),
    ] {
        assert!(db.import_field(&KEY, &bad).is_err());
    }
    assert!(db.contacts().unwrap().is_empty());
    let good = snapshot(vec![record([1; 16], vec![child, root])]);
    assert_eq!(db.import_field(&KEY, &good).unwrap().added, 1);
    assert_eq!(comment(&db, 1), None);
}

#[test]
fn an_event_outside_the_activation_is_not_pulled_in() {
    let (mut a, _) = pair();
    let mut other = log();
    other.save_field(&[8; 32], [1; 16], contact(1)).unwrap();
    let data = a.export_field(&KEY).unwrap();
    assert!(other.import_field(&KEY, &data).is_err());
    assert!(other.export_field(&KEY).is_err());
}

/// Random edits, deletions, restores and choices on three logs, with bundles
/// kept and delivered late, repeated and out of order. After everyone
/// exchanges and settles what is left, all three must be identical, and
/// every value that was ever exchanged must still be in the history.
#[test]
fn three_logs_converge_after_any_order_of_delivery() {
    for seed in 1..=40u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut pick = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let mut logs = [log(), log(), log()];
        let mut written = BTreeSet::new();
        let mut bundles = Vec::new();
        for n in 1..=4u8 {
            logs[usize::from(n) % 3]
                .save_field(&KEY, [n; 16], contact(n))
                .unwrap();
            written.insert(format!("contact {n}"));
        }
        for step in 0..60 {
            let at = pick(3);
            let db = &mut logs[at];
            let here: Vec<u8> = (1..=4u8)
                .filter(|n| {
                    db.conn
                        .query_row(
                            "SELECT count(*) FROM qso_creations WHERE event_id = ?1",
                            [[*n; 16]],
                            |r| r.get::<_, i64>(0),
                        )
                        .unwrap()
                        == 1
                })
                .collect();
            match pick(6) {
                0 | 1 if !here.is_empty() => {
                    let event = here[pick(here.len())];
                    if comment(db, event).is_none() {
                        let id = row(db, event);
                        db.change_qsos(&[QsoChange::Restore(id)]).unwrap();
                    } else if pick(4) == 0 {
                        delete(db, event);
                    } else {
                        let text = format!("log {at} step {step}");
                        edit(db, event, &text);
                        // Recorded as a version, so it must never vanish.
                        db.field_conflicts(&KEY).unwrap();
                        written.insert(text);
                    }
                }
                2 | 3 => bundles.extend(db.export_field(&KEY).ok()),
                4 if !bundles.is_empty() => {
                    let data = &bundles[pick(bundles.len())];
                    db.import_field(&KEY, data).unwrap();
                }
                5 => {
                    if let Some(open) = db.field_conflicts(&KEY).unwrap().first() {
                        let choice = &open.choices[pick(open.choices.len())];
                        db.resolve_field(&KEY, &open.event, &choice.version)
                            .unwrap();
                    }
                }
                _ => {}
            }
        }
        let [a, b, c] = &mut logs;
        for _ in 0..2 {
            send(a, b);
            send(b, c);
            send(c, a);
        }
        for open in a.field_conflicts(&KEY).unwrap() {
            a.resolve_field(&KEY, &open.event, &open.choices[0].version)
                .unwrap();
        }
        send(a, b);
        send(a, c);
        verified(a, b);
        verified(b, c);
        for n in 1..=4 {
            assert_eq!(comment(a, n), comment(b, n), "seed {seed}");
            assert_eq!(comment(a, n), comment(c, n), "seed {seed}");
        }
        let kept: BTreeSet<String> = load_all(&c.conn, &KEY)
            .unwrap()
            .into_values()
            .flat_map(|s| s.versions.into_values())
            .map(|v| v.contact().unwrap().comment.unwrap())
            .collect();
        assert!(written.is_subset(&kept), "seed {seed}");
    }
}

fn since(time: &str) -> (UtcDate, UtcTime) {
    (
        UtcDate::parse_adif("20261217").unwrap(),
        UtcTime::parse_adif(time).unwrap(),
    )
}

/// What the other computers of a folder left, and this one's own bundle.
fn folder(others: &[&Vec<u8>], own: Option<&Vec<u8>>) -> Vec<FieldBundle> {
    let bundle = |own: bool, data: &Vec<u8>| FieldBundle {
        other_computer: !own,
        own,
        data: data.clone(),
    };
    let others = others.iter().map(|data| bundle(false, data));
    others.chain(own.map(|data| bundle(true, data))).collect()
}

#[test]
fn contacts_of_the_day_join_and_the_exchange_shows_who_has_them() {
    let (mut a, mut b) = (log(), log());
    let mut early = contact(1);
    early.time_on = UtcTime::parse_adif("0100").unwrap();
    a.insert_qso(&early).unwrap();
    let gone = a.insert_qso(&contact(2)).unwrap();
    a.change_qsos(&[QsoChange::Delete(gone)]).unwrap();
    a.insert_qso(&contact(3)).unwrap();
    a.insert_qso(&contact(4)).unwrap();

    let start = since("1200");
    let first = a.exchange_field(&KEY, start, &[]).unwrap();
    assert_eq!((first.joined, first.shared, first.only_here), (2, 2, 2));
    let from_a = first.publish.unwrap();
    // Nothing new: the bundle left there still says it all.
    let again = a.exchange_field(&KEY, start, &folder(&[], Some(&from_a)));
    let again = again.unwrap();
    assert_eq!((again.joined, again.publish), (0, None));
    assert_eq!(again.only_here, 2);

    let taken = b.exchange_field(&KEY, start, &folder(&[&from_a], None));
    let taken = taken.unwrap();
    assert_eq!((taken.added, taken.shared, taken.only_here), (2, 2, 0));
    let from_b = taken.publish.unwrap();
    let both = a.exchange_field(&KEY, start, &folder(&[&from_b], Some(&from_a)));
    let both = both.unwrap();
    assert_eq!((both.only_here, both.publish.is_none()), (0, true));
    assert_eq!(both.standing, vec![FieldStanding::Behind(0); 2]);

    // An edit is on one computer only until the other has it.
    let id = a.contacts().unwrap()[1].id.unwrap();
    let mut qso = a.get_qso(id).unwrap().unwrap();
    qso.comment = Some("corrected".into());
    a.change_qsos(&[QsoChange::Update(id, Box::new(qso))])
        .unwrap();
    let edited = a.exchange_field(&KEY, start, &folder(&[&from_b], Some(&from_a)));
    let edited = edited.unwrap();
    assert_eq!(edited.only_here, 1);
    assert_eq!(edited.standing[0], FieldStanding::Behind(1));
    let newer = edited.publish.unwrap();
    let taken = b.exchange_field(&KEY, start, &folder(&[&newer], Some(&from_b)));
    assert_eq!(taken.unwrap().updated, 1);
}

#[test]
fn a_damaged_bundle_is_named_and_the_others_still_count() {
    let (mut a, mut b) = (log(), log());
    a.insert_qso(&contact(1)).unwrap();
    let start = since("0000");
    let good = a.exchange_field(&KEY, start, &[]).unwrap().publish.unwrap();
    let mut bad = good.clone();
    bad[50] ^= 1;
    let pass = b.exchange_field(&KEY, start, &folder(&[&bad, &good], None));
    let pass = pass.unwrap();
    assert!(matches!(pass.standing[0], FieldStanding::Refused(_)));
    assert_eq!(pass.standing[1], FieldStanding::Behind(0));
    assert_eq!((pass.added, pass.only_here), (1, 0));
    // A key that is not this activation's takes nothing in.
    let mut other = log();
    let pass = other
        .exchange_field(&[8; 32], start, &folder(&[&good], None))
        .unwrap();
    assert_eq!((pass.shared, pass.publish), (0, None));
}

#[test]
fn a_restored_backup_takes_back_what_it_had_not_shared_yet() {
    let (mut a, mut b) = (log(), log());
    let start = since("0000");
    a.insert_qso(&contact(1)).unwrap();
    // The backup holds the contact from before it joined the activation.
    let mut backup = log();
    let event: EventId = a
        .conn
        .query_row("SELECT event_id FROM qso_creations", [], |r| r.get(0))
        .unwrap();
    let id = backup.insert_qso(&contact(1)).unwrap();
    backup
        .conn
        .execute(
            "UPDATE qso_creations SET event_id = ?1 WHERE qso_id = ?2",
            params![event, id.0],
        )
        .unwrap();
    let from_a = a.exchange_field(&KEY, start, &[]).unwrap().publish.unwrap();
    b.exchange_field(&KEY, start, &folder(&[&from_a], None))
        .unwrap();
    b.insert_qso(&contact(2)).unwrap();
    let pass = b.exchange_field(&KEY, start, &folder(&[&from_a], None));
    let from_b = pass.unwrap().publish.unwrap();
    let pass = backup.exchange_field(&KEY, start, &folder(&[&from_b, &from_a], None));
    let pass = pass.unwrap();
    assert_eq!((pass.shared, pass.added, pass.conflicts), (2, 1, 0));
    assert_eq!(backup.contacts().unwrap().len(), 2);
}

#[test]
fn receipts_come_from_the_file_and_a_replay_changes_nothing() {
    let (mut a, mut b) = (log(), log());
    let start = since("1200");
    for n in 0..3 {
        a.insert_qso(&contact(n)).unwrap();
    }
    b.insert_qso(&contact(9)).unwrap();
    let (ours, theirs) = (
        a.field_holding(&KEY, start).unwrap(),
        b.field_holding(&KEY, start).unwrap(),
    );
    // Asking again reads nothing, and a new contact is still noticed.
    assert_eq!(a.field_holding(&KEY, start).unwrap(), ours);
    assert_eq!((ours.contacts.len(), theirs.contacts.len()), (3, 1));

    let events: Vec<EventId> = ours.contacts.keys().copied().collect();
    let one = a.field_records(&KEY, &events, 1).unwrap();
    assert_eq!(b.take_field(&KEY, &one).unwrap().added, 1);
    let all = a.field_records(&KEY, &events, 1 << 20).unwrap();
    let taken = b.take_field(&KEY, &all).unwrap();
    assert_eq!((taken.added, taken.refused.len()), (2, 0));
    let receipts: BTreeMap<_, _> = taken.held.iter().copied().collect();
    assert_eq!(receipts, ours.contacts);
    let again = b.take_field(&KEY, &all).unwrap();
    assert_eq!((again.added, again.updated, again.held), (0, 0, taken.held));
    assert_eq!(b.contacts().unwrap().len(), 4);

    // An edit changes the digest of that contact alone.
    let id = a.contacts().unwrap()[0].id.unwrap();
    a.change_qsos(&[QsoChange::Delete(id)]).unwrap();
    let after = a.field_holding(&KEY, start).unwrap();
    let changed = after
        .contacts
        .iter()
        .filter(|(event, sum)| ours.contacts[*event] != **sum);
    assert_eq!(changed.count(), 1);
}

#[test]
fn a_contact_that_cannot_be_taken_does_not_hold_up_the_others() {
    let (mut a, mut b) = (log(), log());
    let start = since("0000");
    for n in 1..4 {
        a.save_field(&KEY, [n; 16], contact(n)).unwrap();
    }
    // This computer has contact 2 in another activation.
    b.save_field(&[8; 32], [2; 16], contact(2)).unwrap();
    let events = [[1; 16], [2; 16], [3; 16], [77; 16]];
    let sent = a.field_records(&KEY, &events, 1 << 20).unwrap();
    let taken = b.take_field(&KEY, &sent).unwrap();
    assert_eq!((taken.added, taken.held.len()), (2, 2));
    assert_eq!(taken.refused.len(), 1);
    assert_eq!(taken.refused[0].0, [2; 16]);
    assert_eq!(b.field_holding(&KEY, start).unwrap().contacts.len(), 2);

    // A history with a gap is refused too, and noise changes nothing.
    edit(&mut a, 3, "corrected");
    let sent = a.field_records(&KEY, &[[3; 16]], 1 << 20).unwrap();
    let mut cut: Snapshot = serde_json::from_str(&sent).unwrap();
    cut.records[0].versions.retain(|v| !v.parents.is_empty());
    let cut = serde_json::to_string(&cut).unwrap();
    let taken = b.take_field(&KEY, &cut).unwrap();
    assert_eq!((taken.held.len(), taken.refused.len()), (0, 1));
    assert!(b.take_field(&KEY, "{}").is_err());
    assert_eq!(b.take_field(&KEY, &sent).unwrap().updated, 1);
}

#[test]
fn a_full_disk_gives_no_receipt_and_the_same_contacts_fit_later() {
    let (mut a, mut b) = (log(), log());
    let mut long = contact(1);
    long.comment = Some("x".repeat(200_000));
    a.save_field(&KEY, [1; 16], long).unwrap();
    let sent = a.field_records(&KEY, &[[1; 16]], 1 << 20).unwrap();
    let pages: i64 = b
        .conn
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    b.conn
        .pragma_update(None, "max_page_count", pages + 2)
        .unwrap();
    assert!(matches!(
        b.take_field(&KEY, &sent),
        Err(StoreError::Storage(_))
    ));
    assert!(b.contacts().unwrap().is_empty());
    b.conn
        .pragma_update(None, "max_page_count", 1_000_000)
        .unwrap();
    assert_eq!(b.take_field(&KEY, &sent).unwrap().added, 1);
}

#[test]
#[ignore = "prints times: run with --release -- --ignored --nocapture"]
fn time_a_long_activation() {
    let mut a = log();
    for n in 0..5000 {
        a.insert_qso(&contact(u8::try_from(n % 250).unwrap()))
            .unwrap();
    }
    for what in ["first", "kept"] {
        let at = std::time::Instant::now();
        a.field_holding(&KEY, since("0000")).unwrap();
        println!("{what}: {:?}", at.elapsed());
    }
    a.insert_qso(&contact(1)).unwrap();
    let at = std::time::Instant::now();
    a.field_holding(&KEY, since("0000")).unwrap();
    println!("after a contact: {:?}", at.elapsed());
}
