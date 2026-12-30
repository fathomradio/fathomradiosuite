// SPDX-License-Identifier: GPL-2.0-or-later

//! A blocking capture loop for a card read directly rather than through a
//! callback. It is written against [`CaptureStream`] so the rules a real
//! card depends on are tested without one:
//!
//! - a capture stream sits in Prepared until it is started, and the kernel's
//!   poll does not wake a Prepared stream, so the loop starts it itself;
//! - an overrun recovery leaves the stream Prepared again;
//! - a card that will not start, or goes quiet without an error, ends in a
//!   fault the operator sees, and the loop never spins a core while waiting.

use std::fmt::Display;
use std::time::{Duration, Instant};

/// Where a capture stream is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamState {
    /// Set up, not yet started (also after an overrun recovery).
    Prepared,
    /// Delivering audio.
    Running,
    /// Anything else (overrun, suspended): reads report it and recovery handles it.
    Other,
}

/// The few calls the loop makes on a capture stream.
pub trait CaptureStream {
    /// What the stream reports when a call fails.
    type Error: Display;
    /// Where the stream is.
    fn state(&self) -> StreamState;
    /// Start a Prepared stream.
    ///
    /// # Errors
    ///
    /// The stream did not start.
    fn start(&mut self) -> Result<(), Self::Error>;
    /// Recover from `err` (an overrun, a suspend). False when the stream
    /// cannot be recovered.
    fn recover(&mut self, err: Self::Error) -> bool;
    /// Wait up to `timeout` for audio. `Ok(false)` on a timeout.
    ///
    /// # Errors
    ///
    /// The wait failed.
    fn wait(&mut self, timeout: Duration) -> Result<bool, Self::Error>;
    /// Read interleaved frames into `buf`. Returns frames read.
    ///
    /// # Errors
    ///
    /// The read failed, for example on an overrun.
    fn read(&mut self, buf: &mut [f32]) -> Result<usize, Self::Error>;
}

/// How long the loop waits before it calls the card stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopLimits {
    /// No audio this long after opening: the card did not start.
    pub first_audio: Duration,
    /// No audio this long after the last block: the card stopped.
    pub stall: Duration,
    /// One wait on the card.
    pub poll: Duration,
    /// Pause after a failed start, so a card that keeps failing does not spin.
    pub retry: Duration,
}

impl Default for LoopLimits {
    /// 5 s for the first audio, 1.5 s between blocks, 200 ms polls and a
    /// 100 ms pause after a failed start.
    fn default() -> Self {
        Self {
            first_audio: Duration::from_secs(5),
            stall: Duration::from_millis(1500),
            poll: Duration::from_millis(200),
            retry: Duration::from_millis(100),
        }
    }
}

/// Read until `stop()` is true, `deliver` returns false, or the card fails.
/// `buf` holds whole frames of `channels` samples. Returns the fault to show
/// the operator, if any. A stop never produces a fault.
pub fn run<S: CaptureStream>(
    stream: &mut S,
    device: &str,
    channels: usize,
    buf: &mut [f32],
    limits: LoopLimits,
    stop: &dyn Fn() -> bool,
    deliver: &mut dyn FnMut(&[f32]) -> bool,
) -> Option<String> {
    let channels = channels.max(1);
    let started = Instant::now();
    let mut last_audio: Option<Instant> = None;
    let quiet = |last_audio: Option<Instant>| {
        last_audio.map_or(started.elapsed() > limits.first_audio, |at| {
            at.elapsed() > limits.stall
        })
    };
    let fault = |message: String| if stop() { None } else { Some(message) };
    while !stop() {
        if stream.state() == StreamState::Prepared {
            if let Err(err) = stream.start() {
                let text = err.to_string();
                if !stream.recover(err) {
                    return fault(format!("{device} did not start: {text}"));
                }
                if quiet(last_audio) {
                    return fault(format!("{device} did not start: {text}"));
                }
                std::thread::sleep(limits.retry);
                continue;
            }
        }
        // Wait with a timeout, so a card that goes quiet without an error is
        // noticed, and a stop is never stuck behind a read.
        match stream.wait(limits.poll) {
            Ok(false) => {
                if quiet(last_audio) {
                    return fault(if last_audio.is_some() {
                        format!("{device} stopped sending audio.")
                    } else {
                        format!("{device} sent no audio after opening.")
                    });
                }
                continue;
            }
            Ok(true) => {}
            Err(err) => {
                let text = err.to_string();
                if !stream.recover(err) {
                    return fault(format!("{device} stopped: {text}"));
                }
                continue;
            }
        }
        match stream.read(buf) {
            Ok(0) => {}
            Ok(frames) => {
                last_audio = Some(Instant::now());
                let end = (frames * channels).min(buf.len());
                if !deliver(&buf[..end]) {
                    return None;
                }
            }
            Err(err) => {
                // An overrun is recoverable; an unplugged card is not.
                let text = err.to_string();
                if !stream.recover(err) {
                    return fault(format!("{device} stopped: {text}"));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A card that behaves like real hardware: poll never wakes while
    /// Prepared, an overrun can be forced, and start can be made to fail.
    struct FakeCard {
        state: StreamState,
        frames_read: usize,
        overrun_at: Option<usize>,
        start_fails: bool,
        starts: usize,
        start_tries: usize,
    }

    impl FakeCard {
        fn new() -> Self {
            Self {
                state: StreamState::Prepared,
                frames_read: 0,
                overrun_at: None,
                start_fails: false,
                starts: 0,
                start_tries: 0,
            }
        }
    }

    impl CaptureStream for FakeCard {
        type Error = String;
        fn state(&self) -> StreamState {
            self.state
        }
        fn start(&mut self) -> Result<(), String> {
            self.start_tries += 1;
            if self.start_fails {
                return Err("Broken pipe".into());
            }
            self.starts += 1;
            self.state = StreamState::Running;
            Ok(())
        }
        fn recover(&mut self, _err: String) -> bool {
            self.state = StreamState::Prepared;
            true
        }
        fn wait(&mut self, timeout: Duration) -> Result<bool, String> {
            if self.state == StreamState::Running {
                std::thread::sleep(Duration::from_millis(1));
                Ok(true)
            } else {
                std::thread::sleep(timeout);
                Ok(false)
            }
        }
        fn read(&mut self, buf: &mut [f32]) -> Result<usize, String> {
            if self.state != StreamState::Running {
                return Ok(0);
            }
            if self.overrun_at.is_some_and(|at| self.frames_read >= at) {
                self.overrun_at = None;
                self.state = StreamState::Other;
                return Err("Broken pipe (overrun)".into());
            }
            buf.fill(0.25);
            self.frames_read += buf.len();
            Ok(buf.len())
        }
    }

    fn limits() -> LoopLimits {
        LoopLimits {
            first_audio: Duration::from_millis(300),
            stall: Duration::from_millis(150),
            poll: Duration::from_millis(10),
            retry: Duration::from_millis(20),
        }
    }

    #[test]
    fn a_prepared_card_is_started_and_survives_an_overrun() {
        let mut card = FakeCard::new();
        card.overrun_at = Some(2_000);
        let mut buf = vec![0f32; 100];
        let blocks = Cell::new(0);
        let stop = || blocks.get() >= 60;
        let fault = run(
            &mut card,
            "hw:Test",
            1,
            &mut buf,
            limits(),
            &stop,
            &mut |_| {
                blocks.set(blocks.get() + 1);
                true
            },
        );
        assert_eq!(fault, None);
        assert_eq!(blocks.get(), 60);
        // Once at the start, once after the overrun left it prepared.
        assert_eq!(card.starts, 2);
    }

    #[test]
    fn a_card_that_will_not_start_faults_without_spinning() {
        let mut card = FakeCard::new();
        card.start_fails = true;
        let mut buf = vec![0f32; 100];
        let opened = Instant::now();
        let fault = run(
            &mut card,
            "hw:Test",
            1,
            &mut buf,
            limits(),
            &|| false,
            &mut |_| true,
        )
        .unwrap();
        assert!(fault.starts_with("hw:Test did not start"), "{fault}");
        assert!(opened.elapsed() >= limits().first_audio);
        // About one try per retry pause, not thousands.
        assert!(card.start_tries < 40, "{} tries", card.start_tries);
    }

    struct Quiet(FakeCard, usize, usize);

    impl CaptureStream for Quiet {
        type Error = String;
        fn state(&self) -> StreamState {
            self.0.state()
        }
        fn start(&mut self) -> Result<(), String> {
            self.0.start()
        }
        fn recover(&mut self, err: String) -> bool {
            self.0.recover(err)
        }
        fn wait(&mut self, timeout: Duration) -> Result<bool, String> {
            self.1 += 1;
            if self.1 > self.2 {
                std::thread::sleep(timeout);
                return Ok(false);
            }
            self.0.wait(timeout)
        }
        fn read(&mut self, buf: &mut [f32]) -> Result<usize, String> {
            self.0.read(buf)
        }
    }

    #[test]
    fn a_card_that_goes_quiet_faults() {
        let mut card = Quiet(FakeCard::new(), 0, 5);
        let mut buf = vec![0f32; 100];
        let fault = run(
            &mut card,
            "hw:Test",
            1,
            &mut buf,
            limits(),
            &|| false,
            &mut |_| true,
        );
        assert_eq!(fault.as_deref(), Some("hw:Test stopped sending audio."));
    }

    #[test]
    fn a_card_that_starts_but_never_sends_gets_the_first_audio_limit() {
        let mut card = Quiet(FakeCard::new(), 0, 0);
        let mut buf = vec![0f32; 100];
        let opened = Instant::now();
        let fault = run(
            &mut card,
            "hw:Test",
            1,
            &mut buf,
            limits(),
            &|| false,
            &mut |_| true,
        );
        assert_eq!(
            fault.as_deref(),
            Some("hw:Test sent no audio after opening.")
        );
        assert!(opened.elapsed() >= limits().first_audio);
    }

    #[test]
    fn a_stop_ends_quietly_and_a_closed_consumer_ends_the_loop() {
        let mut card = FakeCard::new();
        card.start_fails = true;
        let mut buf = vec![0f32; 100];
        let fault = run(
            &mut card,
            "hw:Test",
            1,
            &mut buf,
            limits(),
            &|| true,
            &mut |_| true,
        );
        assert_eq!(fault, None);

        let mut card = FakeCard::new();
        let blocks = Cell::new(0);
        let fault = run(
            &mut card,
            "hw:Test",
            2,
            &mut buf,
            limits(),
            &|| false,
            &mut |block| {
                assert_eq!(block.len() % 2, 0);
                blocks.set(blocks.get() + 1);
                false
            },
        );
        assert_eq!(fault, None);
        assert_eq!(blocks.get(), 1);
    }
}
