//! Key timing to a shaped tone, a block at a time.

use fathom_core::{SendEvent, Sender};

/// Rise and fall of each element, seconds. Shorter edges click.
const EDGE_S: f64 = 0.005;

/// Renders a [`Sender`]'s keying. Time starts at 0 with the first sample.
pub(crate) struct Tone {
    sender: Sender,
    rate: f64,
    step: f64,
    phase: f64,
    level: f64,
    at: u64,
    down: bool,
    /// How far the edge has risen, 0 to 1.
    edge: f64,
}

impl Tone {
    pub(crate) fn new(sender: Sender, rate: u32, pitch_hz: f32, level: f32) -> Self {
        let rate = f64::from(rate);
        Self {
            sender,
            rate,
            step: std::f64::consts::TAU * f64::from(pitch_hz) / rate,
            phase: 0.0,
            level: f64::from(level),
            at: 0,
            down: false,
            edge: 0.0,
        }
    }

    /// The keying from here on, to change its speed.
    pub(crate) fn sender(&mut self) -> &mut Sender {
        &mut self.sender
    }

    pub(crate) fn fill(&mut self, out: &mut [f32]) {
        let time_us = |n: u64| (n as f64 * 1e6 / self.rate) as u64;
        let last = time_us(self.at + out.len() as u64);
        let mut keys = self
            .sender
            .advance(last)
            .into_iter()
            .filter_map(|e| match e {
                SendEvent::Key { at_us, down } => Some((at_us, down)),
                _ => None,
            })
            .peekable();
        let rise = 1.0 / (EDGE_S * self.rate);
        for x in out {
            while let Some((_, down)) = keys.next_if(|&(at, _)| at <= time_us(self.at)) {
                self.down = down;
            }
            self.edge = (self.edge + if self.down { rise } else { -rise }).clamp(0.0, 1.0);
            let shape = 0.5 - 0.5 * (std::f64::consts::PI * self.edge).cos();
            *x = (self.level * shape * self.phase.sin()) as f32;
            self.phase = (self.phase + self.step) % std::f64::consts::TAU;
            self.at += 1;
        }
        // An edge that falls between the last two samples is not lost.
        for (_, down) in keys {
            self.down = down;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Tone;
    use fathom_core::{score_practice, SendSpeed, Sender};

    fn render(text: &str, block: usize) -> Vec<f32> {
        let mut sender = Sender::new(SendSpeed::standard(25.0)).unwrap();
        sender.type_text(text, 100_000).unwrap();
        let mut tone = Tone::new(sender, 8_000, 600.0, 0.5);
        let mut out = vec![0.0; 8_000 * 15];
        out.chunks_mut(block).for_each(|b| tone.fill(b));
        out
    }

    #[test]
    fn the_tone_reads_back_and_does_not_depend_on_the_block_size() {
        let text = "CQ TEST DE N0CALL N0CALL TEST";
        let audio = render(text, 40);
        assert_eq!(score_practice(&audio, 8_000, text).text.trim(), text);
        let other = render(text, 333);
        let differ = audio
            .iter()
            .zip(&other)
            .filter(|(a, b)| (*a - *b).abs() > 0.06)
            .count();
        assert_eq!(differ, 0);
        assert!(audio[..800].iter().all(|x| *x == 0.0));
        assert!(audio.iter().all(|x| x.abs() <= 0.5));
        assert_eq!(audio.last(), Some(&0.0));
        // No clicks: the level never jumps faster than the tone itself.
        let slope = 0.5 * std::f32::consts::TAU * 600.0 / 8_000.0 + 0.05;
        assert!(audio.windows(2).all(|w| (w[1] - w[0]).abs() < slope));
    }
}
