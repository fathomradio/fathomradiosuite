//! Alert sounds on an output that the operator chose. The window makes the
//! sound and this plays it. A window can only play on the usual output,
//! which on some computers is the radio's sound card.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::prelude::{Engine as _, BASE64_STANDARD};
use fathom_audio::SpscRing;

use crate::sound::{from_i16, Convert};
use crate::voice::Sound;

/// What the window sends: one channel of 16 bit samples at this rate.
const RATE: u32 = 48_000;
/// The longest own sound is eight seconds.
const LONGEST: usize = 9 * RATE as usize;

#[derive(Default)]
pub struct Speaker {
    /// Windows that must be silent: muted, or speaking keys the radio.
    quiet: Mutex<HashSet<String>>,
    /// Goes up with every sound and every silence. A sound that is no longer the newest ends.
    newest: AtomicU64,
}

impl Speaker {
    pub fn quiet(&self, window: &str, on: bool) {
        let mut quiet = self.quiet.lock().unwrap_or_else(|p| p.into_inner());
        if on {
            quiet.insert(window.into());
            self.newest.fetch_add(1, Ordering::SeqCst);
        } else {
            quiet.remove(window);
        }
    }

    /// Plays to the end, or until a newer sound or silence. `radios` are
    /// the radio's sound cards, which get no alert.
    pub fn play(
        &self,
        cards: &impl Sound,
        window: &str,
        name: &str,
        radios: &[String],
        data: &str,
    ) -> Result<(), String> {
        if radios.iter().any(|radio| radio == name) {
            return Err(format!(
                "{name} is the radio's sound card. Choose another output for alerts"
            ));
        }
        let mine = {
            let quiet = self.quiet.lock().unwrap_or_else(|p| p.into_inner());
            if quiet.contains(window) {
                return Ok(());
            }
            // Under the lock, so that a silence from now on is newer.
            self.newest.fetch_add(1, Ordering::SeqCst) + 1
        };
        let bytes = BASE64_STANDARD
            .decode(data)
            .map_err(|_| "that is no sound".to_string())?;
        if bytes.len() / 2 > LONGEST {
            return Err("the sound is too long".into());
        }
        let samples: Vec<f32> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| from_i16(i16::from_le_bytes(*b)))
            .collect();
        let ring = Arc::new(SpscRing::new(1 << 15));
        let (rate, open) = cards
            .output(name, ring.clone())
            .map_err(|e| format!("{name} did not open for the alert sound: {e}"))?;
        let mut ours = Vec::new();
        Convert::new(RATE, rate)?.add(&samples, &mut ours);
        // The last samples are still in the card when the ring is empty.
        ours.resize(ours.len() + rate as usize / 5, 0.0);
        let end = Instant::now()
            + Duration::from_secs_f64(ours.len() as f64 / f64::from(rate))
            + Duration::from_secs(2);
        let mut left = &ours[..];
        while !left.is_empty() || !ring.is_empty() {
            if self.newest.load(Ordering::SeqCst) != mine {
                return Ok(());
            }
            if let Some(why) = open.fault() {
                return Err(format!("{name} stopped during the alert sound: {why}"));
            }
            if Instant::now() > end {
                return Err(format!("{name} did not play the alert sound"));
            }
            left = &left[ring.push_slice(left)..];
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::Open;

    struct Card;
    impl Open for Card {
        fn fault(&self) -> Option<String> {
            None
        }
    }

    /// A card that takes what comes, and counts what was not silent.
    #[derive(Default)]
    struct Cards {
        heard: Arc<AtomicU64>,
        opened: AtomicU64,
    }
    impl Sound for Cards {
        fn input(&self, _: &str, _: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
            Err("not asked for".into())
        }
        fn output(
            &self,
            name: &str,
            ring: Arc<SpscRing<f32>>,
        ) -> Result<(u32, Box<dyn Open>), String> {
            if name == "gone" {
                return Err("no such device".into());
            }
            self.opened.fetch_add(1, Ordering::SeqCst);
            let heard = self.heard.clone();
            thread::spawn(move || {
                let mut some = [0.0; 512];
                while Arc::strong_count(&ring) > 1 {
                    let n = ring.pop_slice(&mut some);
                    let loud = some[..n].iter().filter(|s| s.abs() > 0.1).count();
                    heard.fetch_add(loud as u64, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(5));
                }
            });
            Ok((44_100, Box::new(Card)))
        }
    }

    fn steady(samples: usize) -> String {
        BASE64_STANDARD.encode(16_000_i16.to_le_bytes().repeat(samples))
    }

    #[test]
    fn a_sound_is_played_whole_at_the_rate_of_the_card() {
        let (cards, speaker) = (Cards::default(), Speaker::default());
        speaker
            .play(&cards, "main", "desk", &["rig".into()], &steady(4_800))
            .unwrap();
        let heard = cards.heard.load(Ordering::SeqCst);
        assert!((4_300..=4_500).contains(&heard), "{heard}");
    }

    #[test]
    fn the_radio_and_what_is_no_sound_are_refused() {
        let (cards, speaker) = (Cards::default(), Speaker::default());
        let play =
            |name, data: &str| speaker.play(&cards, "main", name, &["".into(), "rig".into()], data);
        assert!(play("rig", &steady(9)).unwrap_err().contains("radio's"));
        assert!(play("desk", "?").is_err());
        assert!(play("desk", &steady(LONGEST + 1)).is_err());
        assert_eq!(cards.opened.load(Ordering::SeqCst), 0);
        assert!(play("gone", &steady(9)).unwrap_err().contains("gone"));
    }

    #[test]
    fn a_quiet_window_plays_nothing_and_silence_ends_a_sound() {
        let (cards, speaker) = (Cards::default(), Arc::new(Speaker::default()));
        speaker.quiet("main", true);
        let long = steady(4 * RATE as usize);
        speaker.play(&cards, "main", "desk", &[], &long).unwrap();
        assert_eq!(cards.opened.load(Ordering::SeqCst), 0);
        speaker.quiet("main", false);
        let other = speaker.clone();
        let hush = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            other.quiet("main", true);
        });
        let from = Instant::now();
        speaker.play(&cards, "main", "desk", &[], &long).unwrap();
        hush.join().unwrap();
        assert!(from.elapsed() < Duration::from_secs(2));
        assert_eq!(cards.opened.load(Ordering::SeqCst), 1);
    }
}
