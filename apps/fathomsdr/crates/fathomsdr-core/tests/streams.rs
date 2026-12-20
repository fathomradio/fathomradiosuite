use fathomsdr_core::{
    negotiate, Block, Continuity, Delivery, Fanout, NegotiationError, Payload, Step, StreamOffer,
    StreamRequest, STREAM_VERSIONS,
};

fn offer() -> StreamOffer {
    StreamOffer {
        versions: STREAM_VERSIONS,
        payloads: vec![Payload::Iq],
        sample_rate: 24_000,
    }
}

fn request(client: &str) -> StreamRequest {
    StreamRequest {
        client: client.into(),
        versions: (1, 3),
        payload: Payload::Iq,
        sample_rate: None,
        queue_blocks: 4,
    }
}

fn block(epoch: usize, start: u64, n: usize) -> Block {
    Block {
        epoch,
        start_sample: start,
        center_hz: Some(7_100_000.0),
        sample_rate: 24_000.0,
        utc_ns: None,
        gain_db: None,
        discontinuity: false,
        clipped: 0,
        samples: vec![[0.0, 0.0]; n],
    }
}

#[test]
fn picks_highest_common_version() {
    let a = negotiate(&offer(), &request(" cw ")).unwrap();
    assert_eq!(
        (a.client.as_str(), a.version, a.sample_rate),
        ("cw", 1, 24_000)
    );
}

#[test]
fn refuses_with_a_reason() {
    let mut r = request("digital");
    r.versions = (2, 3);
    assert!(matches!(
        negotiate(&offer(), &r),
        Err(NegotiationError::NoCommonVersion { .. })
    ));
    let mut r = request("digital");
    r.versions = (3, 1);
    assert_eq!(
        negotiate(&offer(), &r),
        Err(NegotiationError::InvalidRange { min: 3, max: 1 })
    );
    let mut r = request("digital");
    r.payload = Payload::Audio;
    assert_eq!(
        negotiate(&offer(), &r),
        Err(NegotiationError::PayloadUnavailable(Payload::Audio))
    );
    let mut r = request("digital");
    r.sample_rate = Some(48_000);
    assert_eq!(
        negotiate(&offer(), &r),
        Err(NegotiationError::RateMismatch {
            offered: 24_000,
            requested: 48_000
        })
    );
    let mut r = request("digital");
    r.queue_blocks = 0;
    assert_eq!(negotiate(&offer(), &r), Err(NegotiationError::QueueSize(0)));
    assert_eq!(
        negotiate(&offer(), &request(" ")),
        Err(NegotiationError::MissingClient)
    );
}

#[test]
fn continuity_steps() {
    let mut c = Continuity::new();
    assert_eq!(c.observe(&block(0, 0, 100)), Step::First);
    assert_eq!(c.observe(&block(0, 100, 100)), Step::Continues);
    assert_eq!(c.observe(&block(0, 150, 100)), Step::Stale);
    assert_eq!(
        c.observe(&block(0, 400, 100)),
        Step::Missing { samples: 200 }
    );
    let mut flagged = block(0, 500, 100);
    flagged.discontinuity = true;
    assert_eq!(c.observe(&flagged), Step::Discontinuity);
    assert_eq!(c.observe(&block(1, 600, 100)), Step::Retuned { epoch: 1 });
    assert_eq!(c.observe(&block(0, 700, 100)), Step::Stale);
    assert_eq!(c.observe(&block(1, 700, 100)), Step::Continues);
}

/// Two negotiated clients share a capture. One stalls; the other keeps a
/// continuous stream through a retune, and the stalled one sees its own gap.
#[test]
fn two_clients_and_a_stalled_subscriber() {
    let cw = negotiate(&offer(), &request("cw")).unwrap();
    let mut slow = request("digital");
    slow.queue_blocks = 2;
    let digital = negotiate(&offer(), &slow).unwrap();

    let mut fanout = Fanout::new();
    let cw_sub = fanout.subscribe(cw.queue_blocks);
    let digital_sub = fanout.subscribe(digital.queue_blocks);
    let mut cw_steps = Vec::new();
    let mut cw_check = Continuity::new();

    let blocks = [
        block(0, 0, 100),
        block(0, 100, 100),
        block(0, 200, 100),
        block(1, 300, 100),
        block(1, 400, 100),
    ];
    for b in blocks {
        fanout.publish(b);
        while let Some(Delivery::Block(b)) = fanout.next(cw_sub) {
            cw_steps.push(cw_check.observe(&b));
        }
    }
    fanout.end("capture stopped");
    assert_eq!(
        cw_steps,
        [
            Step::First,
            Step::Continues,
            Step::Continues,
            Step::Retuned { epoch: 1 },
            Step::Continues
        ]
    );
    assert_eq!(
        fanout.next(cw_sub),
        Some(Delivery::Ended("capture stopped".into()))
    );

    // The stalled client wakes up holding only its newest two blocks.
    let mut digital_check = Continuity::new();
    assert_eq!(
        fanout.next(digital_sub),
        Some(Delivery::Gap {
            blocks: 3,
            samples: 300
        })
    );
    let mut steps = Vec::new();
    while let Some(Delivery::Block(b)) = fanout.next(digital_sub) {
        steps.push(digital_check.observe(&b));
    }
    assert_eq!(steps, [Step::First, Step::Continues]);
}
