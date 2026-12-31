//! Joining frames into messages.
//!
//! From the js8 crate by Pieter Ibelings (<https://github.com/ibelinp/js8>),
//! copyright 2026, under the MIT License in `LICENSE-js8`. Section numbers are
//! those of its `JS8_SPEC.md`.

use crate::frame::Frame;

use crate::frames::read;

/// A message, or as much of one as was heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// Audio frequency of the first frame, Hz.
    pub freq_hz: f32,
    /// The frames' texts joined, as JS8Call shows them.
    pub text: String,
    /// How many frames it took.
    pub frames: usize,
    /// True if both the First and the Last frame were heard.
    pub complete: bool,
}

/// Collects decoded frames and hands back each message as its Last frame
/// arrives. Feed it every JS8 decode, slot after slot.
#[derive(Debug)]
pub struct Assembler {
    tolerance_hz: f32,
    pending: Vec<Message>,
}

impl Assembler {
    /// Frames count as one station when they are no further apart than this.
    #[must_use]
    pub fn new(tolerance_hz: f32) -> Self {
        Self {
            tolerance_hz,
            pending: Vec::new(),
        }
    }

    /// Add one decoded frame. Returns the message it finishes, if any.
    pub fn add(&mut self, frame: Frame, freq_hz: f32) -> Option<Message> {
        let text = read(frame).text;
        let near = self
            .pending
            .iter()
            .position(|m| (m.freq_hz - freq_hz).abs() <= self.tolerance_hz);
        let mut msg = match near {
            // A First frame starts over, whatever was pending there.
            Some(i) if !frame.is_first() => self.pending.swap_remove(i),
            Some(i) => {
                self.pending.swap_remove(i);
                Message {
                    freq_hz,
                    text: String::new(),
                    frames: 0,
                    complete: true,
                }
            }
            // Joining part-way through: keep it, but it is not complete.
            None => Message {
                freq_hz,
                text: String::new(),
                frames: 0,
                complete: frame.is_first(),
            },
        };
        msg.text += &text;
        msg.frames += 1;
        if frame.is_last() {
            Some(msg)
        } else {
            self.pending.push(msg);
            None
        }
    }

    /// Messages still waiting for their Last frame.
    pub fn pending(&self) -> &[Message] {
        &self.pending
    }

    /// Give up on everything pending, e.g. when the band goes quiet or the
    /// frequency changes; what was heard comes back marked incomplete.
    pub fn flush(&mut self) -> Vec<Message> {
        let mut out = std::mem::take(&mut self.pending);
        for m in &mut out {
            m.complete = false;
        }
        out
    }
}
