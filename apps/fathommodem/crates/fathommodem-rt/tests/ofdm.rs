// SPDX-License-Identifier: GPL-2.0-or-later

use fathommodem_fec::{BlockSize, Rate};
use fathommodem_phy::Modulation;
use fathommodem_rt::ofdm::{CodedOfdm, OfdmModem, OfdmSettings};
use fathommodem_rt::sim::{measure_coded_pipelined, measure_pipelined};
use fathommodem_rt::{OverrunEvent, RuntimeConfig, Threading};
use fathommodem_sim::{measure, ChannelConfig, Interferer, Keying, Profile, Trial};

fn quiet(_: OverrunEvent) {}

fn single() -> RuntimeConfig {
    RuntimeConfig {
        threading: Threading::Single,
        ..RuntimeConfig::default()
    }
}

fn coded(modulation: Modulation, rate: Rate, blocks: u8) -> CodedOfdm {
    CodedOfdm::new(
        OfdmSettings::wide(modulation, BlockSize::Long, blocks),
        rate,
        20,
    )
    .expect("coded modem")
}

fn config(fading: Option<Profile>, snr_db: f64) -> ChannelConfig {
    let mut config = ChannelConfig::clean(8000);
    config.fading = fading.map(Profile::params);
    config.snr_db = Some(snr_db);
    config
}

#[test]
fn uncoded_trials_match_threaded_single_and_batch() {
    let mut modem = OfdmModem::new(OfdmSettings::wide(Modulation::Qam16, BlockSize::Short, 3));
    let mut config = config(Some(Profile::Moderate), 18.0);
    config.offset_hz = 23.0;
    let trial = Trial {
        bit_count: 5000,
        frame_bits: 256,
        seed: 3,
    };
    let batch = measure(&mut modem, &config, trial).expect("batch");
    let (m1, _) =
        measure_pipelined(&mut modem, &config, trial, &single(), None, &quiet).expect("single");
    let (m2, _) = measure_pipelined(
        &mut modem,
        &config,
        trial,
        &RuntimeConfig::default(),
        None,
        &quiet,
    )
    .expect("threaded");
    assert_eq!(m1, batch);
    assert_eq!(m2, batch);
    assert!(batch.ber() < 0.05, "{}", batch.ber());
}

#[test]
fn coded_trials_match_threaded_single_and_batch() {
    let mut modem = coded(Modulation::Qpsk, Rate::R1_2, 2);
    let config = config(Some(Profile::Poor), 8.0);
    let trial = Trial {
        bit_count: 10_000,
        frame_bits: 1152,
        seed: 17,
    };
    let batch = measure(&mut modem, &config, trial).expect("batch");
    let (m1, s1, _) =
        measure_coded_pipelined(&mut modem, &config, trial, &single(), 0, None, &quiet)
            .expect("single");
    let (m2, s2, r2) = measure_coded_pipelined(
        &mut modem,
        &config,
        trial,
        &RuntimeConfig::default(),
        2,
        None,
        &quiet,
    )
    .expect("threaded");
    assert_eq!(m1, batch);
    assert_eq!(m2, batch);
    assert_eq!(s1, s2);
    // 10000 bits in frames of two 1152-bit codewords: five frames.
    assert_eq!(s1.codewords, 10);
    // Source, three stages, two decoder workers.
    assert_eq!(r2.threads.len(), 6);
}

#[test]
fn coded_frames_survive_each_fading_profile() {
    for (profile, snr_db) in [
        (None, 4.0),
        (Some(Profile::Good), 12.0),
        (Some(Profile::Moderate), 12.0),
        (Some(Profile::Poor), 12.0),
    ] {
        let mut modem = coded(Modulation::Qpsk, Rate::R1_2, 4);
        let trial = Trial {
            bit_count: 2 * modem.frame_info_bits(),
            frame_bits: 1152,
            seed: 9,
        };
        let m = measure(&mut modem, &config(profile, snr_db), trial).expect("measure");
        assert_eq!(m.bit_errors, 0, "{profile:?}");
    }
}

#[test]
fn offset_drift_and_a_steady_carrier_are_handled() {
    let mut modem = coded(Modulation::Qam16, Rate::R1_2, 4);
    let mut config = config(Some(Profile::Moderate), 22.0);
    config.offset_hz = -120.0;
    config.drift_hz_per_s = 1.5;
    config.interferers = vec![Interferer {
        freq_hz: 1500.0,
        level_db: -10.0,
        keying: Keying::Steady,
    }];
    let trial = Trial {
        bit_count: 3 * modem.frame_info_bits(),
        frame_bits: 1152,
        seed: 4,
    };
    let m = measure(&mut modem, &config, trial).expect("measure");
    assert_eq!(m.bit_errors, 0);
}

#[test]
fn a_strong_carrier_on_a_pilot_is_left_out() {
    // 0 dB against the whole signal is about 19 dB above one carrier.
    // It sits on the centre carrier, which is a pilot.
    let mut modem = coded(Modulation::Qpsk, Rate::R1_2, 4);
    let mut config = config(Some(Profile::Moderate), 12.0);
    config.interferers = vec![Interferer {
        freq_hz: 1500.0,
        level_db: 0.0,
        keying: Keying::Steady,
    }];
    let trial = Trial {
        bit_count: 2 * modem.frame_info_bits(),
        frame_bits: 1152,
        seed: 6,
    };
    let m = measure(&mut modem, &config, trial).expect("measure");
    assert_eq!(m.bit_errors, 0);
}

#[test]
fn long_frames_survive_a_sample_clock_offset() {
    // Frames of 24 long codewords are about 19 s; at 300 ppm the last
    // symbols arrive 23 baseband samples late, beyond the cyclic prefix.
    let mut modem = coded(Modulation::Qpsk, Rate::R1_2, 24);
    for ppm in [300.0, -300.0] {
        let mut config = config(Some(Profile::Moderate), 12.0);
        config.clock_ppm = ppm;
        let trial = Trial {
            bit_count: 2 * modem.frame_info_bits(),
            frame_bits: 1152,
            seed: 3,
        };
        let batch = measure(&mut modem, &config, trial).expect("batch");
        assert_eq!(batch.bit_errors, 0, "{ppm} ppm");
        let (streamed, _, _) =
            measure_coded_pipelined(&mut modem, &config, trial, &single(), 0, None, &quiet)
                .expect("streamed");
        assert_eq!(streamed, batch, "{ppm} ppm");
    }
}
