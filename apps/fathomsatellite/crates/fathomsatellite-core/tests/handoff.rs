use fathomsatellite_core::{ContactDraft, HandoffError, HandoffQueue};

fn draft() -> ContactDraft {
    ContactDraft {
        utc: 1_767_225_600,
        satellite: " AO-91 ".into(),
        catalog_id: 43017,
        mode: "fm".into(),
        uplink_hz: 435_250_000,
        downlink_hz: 145_960_000,
        station: "n0call".into(),
        station_grid: "fn31PR".into(),
        partner: "K1ABC".into(),
        partner_grid: "FN42".into(),
    }
}

#[test]
fn review_normalizes_and_ids_are_stable() {
    let a = draft().review().unwrap();
    let c = a.contact();
    assert_eq!(c.satellite, "AO-91");
    assert_eq!(c.mode, "FM");
    assert_eq!(c.station, "N0CALL");
    assert_eq!(c.station_grid, "FN31pr");
    assert_eq!(a.id().len(), 16);
    assert_eq!(a.id(), draft().review().unwrap().id());

    let mut later = draft();
    later.utc += 1;
    assert_ne!(a.id(), later.review().unwrap().id());
}

#[test]
fn review_rejects_incomplete_contacts() {
    let mut d = draft();
    d.satellite = "  ".into();
    assert_eq!(d.review(), Err(HandoffError::MissingField("satellite")));
    let mut d = draft();
    d.uplink_hz = 0;
    assert_eq!(
        d.review(),
        Err(HandoffError::MissingField("frequency pair"))
    );
    let mut d = draft();
    d.partner = "ABC".into();
    assert_eq!(d.review(), Err(HandoffError::InvalidCall("partner")));
    let mut d = draft();
    d.station_grid = "FN3".into();
    assert_eq!(d.review(), Err(HandoffError::InvalidGrid("station grid")));
    let mut d = draft();
    d.partner_grid = "ZZ00".into();
    assert_eq!(d.review(), Err(HandoffError::InvalidGrid("partner grid")));
}

#[test]
fn queue_retains_until_acknowledged_and_retries_idempotently() {
    let mut q = HandoffQueue::new();
    let h = draft().review().unwrap();
    let id = h.id().to_string();
    assert_eq!(q.offer(h.clone()), Ok(true));
    assert_eq!(q.offer(h.clone()), Ok(false));
    assert_eq!(q.pending().len(), 1);

    // A reconnect resends the same pending contact.
    assert_eq!(q.pending()[0].id(), id);

    assert_eq!(q.acknowledge(&id).unwrap(), h);
    assert!(q.pending().is_empty());
    assert_eq!(q.acknowledge(&id), Err(HandoffError::UnknownId(id)));
}
