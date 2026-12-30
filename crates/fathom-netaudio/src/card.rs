// SPDX-License-Identifier: GPL-2.0-or-later

//! Sound inputs, and the two channels of one as receive streams.
//!
//! Some radios give the main receiver on the left channel and the second one on
//! the right. Each becomes a stream with a name of its own, so any app can read
//! either.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fathom_audio::{open_input_with, AudioStream, InputChannels, InputOptions, SpscRing};
use fathom_stream::Listing;

use crate::assemble::Piece;
use crate::run::Output;

/// Without any sound from the input for this long, it is taken as gone.
const QUIET: Duration = Duration::from_secs(5);

/// Where the sound comes from.
pub trait Ear: Send {
    /// Samples a second in each channel.
    fn rate(&self) -> u32;
    /// Add what came since the last call. It does not wait.
    ///
    /// # Errors
    ///
    /// Why nothing more comes.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String>;
    /// Whether samples were lost since the last time it was asked.
    fn gap(&mut self) -> bool {
        false
    }
}

/// A sound input of this computer.
pub struct Input {
    stream: AudioStream,
    ring: Arc<SpscRing<f32>>,
    rate: u32,
    last: Instant,
    lost: u64,
}

impl Input {
    /// Open the input with this name, at `rate` or its own. With `pairs`, the
    /// left and the right channel come in turn, and otherwise their mean.
    ///
    /// # Errors
    ///
    /// There is none, or it does not offer the rate.
    pub fn open(name: &str, rate: Option<u32>, pairs: bool) -> Result<Self, String> {
        let ring = Arc::new(SpscRing::new(192_000));
        let options = InputOptions {
            device: Some(name.into()),
            sample_rate_hz: rate,
            channels: if pairs {
                InputChannels::Iq
            } else {
                InputChannels::Mono
            },
            ..InputOptions::default()
        };
        let stream = open_input_with(&options, Arc::clone(&ring)).map_err(|e| e.to_string())?;
        Ok(Self {
            rate: stream.format().sample_rate_hz,
            stream,
            ring,
            last: Instant::now(),
            lost: 0,
        })
    }
}

impl Ear for Input {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        let mut some = [0.0; 4_800];
        loop {
            let n = self.ring.pop_slice(&mut some);
            if n == 0 {
                break;
            }
            self.last = Instant::now();
            out.extend_from_slice(&some[..n]);
        }
        if let Some(fault) = self.stream.fault() {
            return Err(format!("the sound input stopped: {fault}"));
        }
        if self.last.elapsed() > QUIET {
            return Err("the sound input gives nothing any more".into());
        }
        Ok(())
    }

    fn gap(&mut self) -> bool {
        let lost = self.stream.dropped();
        std::mem::replace(&mut self.lost, lost) != lost
    }
}

/// One channel of the input as a stream.
struct Side {
    output: Output,
    _listing: Listing,
}

/// The left and the right channel of an input, each as a stream when it has a
/// name.
pub struct Channels {
    sides: [Option<Side>; 2],
}

impl Channels {
    /// Offer them at `rate` under these names, left first, in the list `dir`.
    ///
    /// # Errors
    ///
    /// Neither has a name, or one cannot be used.
    pub fn offer(dir: &Path, names: [Option<&str>; 2], rate: u32) -> Result<Self, String> {
        if names == [None, None] {
            return Err("give the left or the right channel a name".into());
        }
        let here = "127.0.0.1:0".parse().map_err(|_| "no address here")?;
        let side = |name: Option<&str>| {
            name.map(|name| {
                let output = Output::bind(here, rate)?;
                let _listing = output.name(dir, name)?;
                Ok::<_, String>(Side { output, _listing })
            })
            .transpose()
        };
        Ok(Self {
            sides: [side(names[0])?, side(names[1])?],
        })
    }

    /// Pass on what `ear` hears, left and right in turn, until `stop`.
    ///
    /// # Errors
    ///
    /// Why the input stopped.
    pub fn run(&mut self, mut ear: impl Ear, stop: &AtomicBool) -> Result<(), String> {
        let mut heard = Vec::new();
        let done = loop {
            if stop.load(Ordering::SeqCst) {
                break Ok(());
            }
            let read = ear.read(&mut heard);
            let gap = ear.gap();
            let whole = heard.len() / 2 * 2;
            for (n, side) in self.sides.iter_mut().enumerate() {
                let Some(side) = side else { continue };
                if gap {
                    side.output.put(Piece::Start);
                }
                let samples = heard[..whole].iter().skip(n).step_by(2).copied();
                side.output.put(Piece::Audio(samples.collect()));
            }
            heard.drain(..whole);
            if let Err(why) = read {
                break Err(why);
            }
            thread::sleep(Duration::from_millis(10));
        };
        for side in self.sides.iter_mut().flatten() {
            side.output
                .end(done.as_ref().err().map_or("stopped", String::as_str));
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use fathom_stream::{find_stream, Event, Payload, StreamClient, StreamRequest};

    use super::*;

    /// Left counts up and right counts down. An odd number comes each time.
    struct Pairs(i32, bool);

    impl Ear for Pairs {
        fn rate(&self) -> u32 {
            8_000
        }

        fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
            for _ in 0..161 {
                let n = (self.0 / 2 % 10_000) as f32 / 32_768.0;
                out.push(if self.0 % 2 == 0 { n } else { -n });
                self.0 += 1;
            }
            Ok(())
        }

        fn gap(&mut self) -> bool {
            std::mem::take(&mut self.1)
        }
    }

    #[test]
    fn each_channel_is_a_stream_with_its_own_name() {
        let dir = std::env::temp_dir().join(format!("fathom-card-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(Channels::offer(&dir, [None, None], 8_000).is_err());
        assert!(Channels::offer(&dir, [Some("Same"), Some("same")], 8_000).is_err());
        let names = [Some("Main"), Some("Second")];
        let mut channels = Channels::offer(&dir, names, 8_000).unwrap();
        let mut readers = names.map(|name| {
            let at = find_stream(&dir, name.unwrap()).unwrap().addr;
            let request = StreamRequest::new("test", Payload::Audio);
            StreamClient::connect(at, &request, Duration::from_secs(5)).unwrap()
        });
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&stop);
        let running = thread::spawn(move || channels.run(Pairs(0, true), &ended));
        for (sign, reader) in [1.0, -1.0].into_iter().zip(&mut readers) {
            let mut all = Vec::new();
            while all.len() < 1_600 {
                match reader.next_event().unwrap() {
                    Some(Event::Block(block)) => {
                        assert_eq!(block.discontinuity, all.is_empty());
                        all.extend(block.values);
                    }
                    other => panic!("{other:?}"),
                }
            }
            let step = sign / 32_768.0;
            assert!(all.windows(2).all(|w| w[1] - w[0] == step), "{sign}");
        }
        stop.store(true, Ordering::SeqCst);
        running.join().unwrap().unwrap();
        assert!(find_stream(&dir, "Main").is_err(), "the names are gone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
