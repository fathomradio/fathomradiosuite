//! The kinds of Hell for `decode` and `listen`. The letters are drawn as lines of
//! text, to be read by eye.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::hell::{columns_in, drawn, Column, HellConfig, HellKind, HellReceiver};

use crate::keyboard::io_err;
use crate::listen::Listener;

/// How wide a line is on the screen: 16 letters of Feld-Hell, 6.4 seconds.
const LINE: usize = 112;

pub(crate) struct HellReader {
    kind: HellKind,
    receiver: HellReceiver,
    line: Vec<Column>,
}

impl HellReader {
    pub(crate) fn new(config: HellConfig) -> Self {
        Self {
            kind: config.kind,
            receiver: HellReceiver::new(config),
            line: Vec::new(),
        }
    }
}

impl Listener for HellReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        self.receiver
            .push(samples, rate, &mut self.line)
            .map_err(|e| e.to_string())?;
        let full = columns_in(self.kind, LINE);
        while self.line.len() >= full {
            let rest = self.line.split_off(full);
            let line = std::mem::replace(&mut self.line, rest);
            writeln!(out, "{}", drawn(self.kind, &line)).map_err(io_err)?;
        }
        out.flush().map_err(io_err)
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.receiver.reset();
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            return Ok(());
        }
        writeln!(out, "{}", drawn(self.kind, &line)).map_err(io_err)
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.reset(out)
    }
}
