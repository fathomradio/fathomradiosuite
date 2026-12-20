use std::sync::Arc;

use fathomsdr_core::{Block, ReplayBuffer};

fn block(epoch: usize, start: u64, n: usize) -> Arc<Block> {
    Arc::new(Block {
        epoch,
        start_sample: start,
        center_hz: Some(7_106_000.0),
        sample_rate: 24_000.0,
        utc_ns: Some(1_000 + i128::from(start)),
        gain_db: Some(20.0),
        discontinuity: false,
        clipped: 0,
        samples: vec![[0.0, 0.0]; n],
    })
}

#[test]
fn keeps_the_newest_blocks_within_budget() {
    let mut r = ReplayBuffer::new(250);
    assert!(r.latest(100).is_none());
    for i in 0..5 {
        r.push(block(0, i * 100, 100));
    }
    assert_eq!(r.held_samples(), 200);
    let replay = r.latest(1_000).unwrap();
    assert_eq!((replay.start_sample, replay.samples), (300, 200));
    let replay = r.latest(50).unwrap();
    assert_eq!((replay.start_sample, replay.samples), (400, 100));
}

#[test]
fn selection_stops_at_retune_gap_and_discontinuity() {
    let mut r = ReplayBuffer::new(10_000);
    r.push(block(0, 0, 100));
    r.push(block(1, 100, 100));
    r.push(block(1, 200, 100));
    let replay = r.latest(1_000).unwrap();
    assert_eq!(
        (replay.epoch, replay.start_sample, replay.samples),
        (1, 100, 200)
    );
    // Calibration and UTC travel with the original blocks.
    assert_eq!(replay.blocks[0].gain_db, Some(20.0));
    assert_eq!(replay.blocks[0].utc_ns, Some(1_100));

    r.push(block(1, 400, 100)); // 100 samples missing
    assert_eq!(r.latest(1_000).unwrap().start_sample, 400);

    let mut flagged = (*block(1, 500, 100)).clone();
    flagged.discontinuity = true;
    r.push(Arc::new(flagged));
    assert_eq!(r.latest(1_000).unwrap().start_sample, 500);
}

#[test]
fn one_oversized_block_is_kept() {
    let mut r = ReplayBuffer::new(10);
    r.push(block(0, 0, 100));
    assert_eq!(r.latest(10).unwrap().samples, 100);
}
