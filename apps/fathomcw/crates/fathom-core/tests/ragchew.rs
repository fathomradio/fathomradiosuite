//! Two stations in a ragchew: long free text with few calls, a question
//! mark, prosigns, and the other station sending in between. The live
//! monitor rescans the last 12 s every second, so each character is read in
//! many windows and committed once. Free text must come through as cleanly
//! as a contest exchange does.

use std::collections::BTreeMap;

use fathom_core::{levenshtein, render_audio, Fist, Monitor, MonitorConfig, Station};

const RATE: u32 = 8_000;

const OVERS: [(usize, &str); 4] = [
    (0, "CQ CQ DE K1AMXT K1AMXT K"),
    (1, "K1AMXT DE N7AMQX GE OM TNX FER CALL = UR RST 579 579 = NAME HR IS OPA = QTH DENVER CO = HW CPY? K1AMXT DE N7AMQX <KN>"),
    (0, "N7AMQX DE K1AMXT R R FB OPA = UR RST 559 = NAME IS OPB = WX CLDY ES COLD 28F = HW? N7AMQX DE K1AMXT <KN>"),
    (1, "K1AMXT DE N7AMQX R FB OPB = RIG IS 5W ES VERTICAL = TNX FER QSO 73 <SK> K1AMXT DE N7AMQX TU"),
];

fn seconds_for(station: &Station) -> f32 {
    let mut solo = station.clone();
    solo.start_sec = 0.0;
    let audio = render_audio(std::slice::from_ref(&solo), RATE, 90.0, 1e-6, 1);
    let peak = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    audio
        .iter()
        .rposition(|x| x.abs() > peak * 0.3)
        .unwrap_or(0) as f32
        / RATE as f32
}

fn squash(text: &str) -> String {
    text.split_whitespace()
        .collect::<String>()
        .replace("<KN>", "(")
}

/// Character error rate of each station's copy, spaces ignored.
fn ragchew_cer(fists: [(Fist, f32, f32); 2], snr_db: f32) -> Vec<(f32, String)> {
    let pitch = [650.0f32, 800.0];
    let mut stations = Vec::new();
    let mut t = 1.0f32;
    for (k, (who, text)) in OVERS.iter().enumerate() {
        let (fist, wpm, jitter) = fists[*who];
        let mut st = Station::new(*text, pitch[*who], wpm, snr_db);
        st.fist = fist;
        st.jitter = jitter;
        st.seed = 11 + k as u64;
        let length = seconds_for(&st);
        st.start_sec = t;
        t += length + 2.0;
        stations.push(st);
    }
    let audio = render_audio(&stations, RATE, t + 5.0, 0.02, 7);
    let mut cfg = MonitorConfig::audio(RATE);
    cfg.workers = 1;
    cfg.time_utc = Some("1200".into());
    let mut monitor = Monitor::new(cfg);
    monitor.set_columns(false);
    let mut copy: BTreeMap<u32, (f32, String)> = BTreeMap::new();
    for block in audio.chunks(RATE as usize / 10) {
        for ch in monitor.push_real(block).channels {
            copy.insert(ch.id, (ch.frequency_hz, ch.text));
        }
    }
    (0..2)
        .map(|who| {
            let sent: String = OVERS
                .iter()
                .filter(|(w, _)| *w == who)
                .map(|(_, text)| squash(text))
                .collect();
            let heard = copy
                .values()
                .filter(|(f, _)| (f - pitch[who]).abs() < 40.0)
                .max_by_key(|(_, text)| text.len())
                .map(|(_, text)| text.clone())
                .unwrap_or_default();
            let cer = levenshtein(&sent, &squash(&heard)) as f32 / sent.len() as f32;
            (cer, heard)
        })
        .collect()
}

#[test]
fn ragchew_copy_from_a_keyer_and_a_straight_key() {
    let results = ragchew_cer(
        [(Fist::Paddle, 22.0, 0.08), (Fist::Straight, 18.0, 0.15)],
        6.0,
    );
    for (cer, heard) in &results {
        assert!(*cer < 0.08, "CER {cer:.3}: {heard}");
    }
}

#[test]
fn ragchew_machine_copy_is_clean() {
    let results = ragchew_cer(
        [(Fist::Machine, 20.0, 0.0), (Fist::Machine, 25.0, 0.0)],
        6.0,
    );
    for (cer, heard) in &results {
        assert!(*cer < 0.03, "CER {cer:.3}: {heard}");
    }
}
