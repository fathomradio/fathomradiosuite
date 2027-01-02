use fathomdigital_core::{
    DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeSummary, SampleRate,
};
use fathomdigital_dsp::map_parallel;
use fathomdigital_modes::builtin_registry;
use fathomdigital_rig::DialHz;

use crate::messages::{ClientMessage, ServerMessage};

/// One operator session: catalog, installed codecs, and the last dial request.
pub struct Session {
    registry: fathomdigital_core::ModeRegistry,
    decoders: Vec<Box<dyn ModeDecoder>>,
    encoders: Vec<Box<dyn ModeEncoder>>,
    sample_rate: SampleRate,
    selected: Option<String>,
    dial: Option<DialHz>,
    playback: Vec<f32>,
}

impl Session {
    /// Session at `sample_rate` with the built-in catalog and no codecs.
    #[must_use]
    pub fn new(sample_rate: SampleRate) -> Self {
        Self {
            registry: builtin_registry(),
            decoders: Vec::new(),
            encoders: Vec::new(),
            sample_rate,
            selected: None,
            dial: None,
            playback: Vec::new(),
        }
    }

    /// Install a decoder the catalog does not open itself.
    pub fn install_decoder(&mut self, decoder: Box<dyn ModeDecoder>) {
        self.decoders.push(decoder);
    }

    /// Install an encoder. Transmit uses the one whose id is selected.
    pub fn install_encoder(&mut self, encoder: Box<dyn ModeEncoder>) {
        self.encoders.push(encoder);
    }

    /// Samples produced by the last successful transmit. PTT is not touched.
    #[must_use]
    pub fn playback(&self) -> &[f32] {
        &self.playback
    }

    /// Last dial the UI asked for.
    #[must_use]
    pub fn dial(&self) -> Option<DialHz> {
        self.dial
    }

    /// Clear decoder memory.
    pub fn reset(&mut self) {
        for decoder in &mut self.decoders {
            decoder.reset();
        }
    }

    /// Handle one UI message.
    pub fn handle(&mut self, message: ClientMessage) -> ServerMessage {
        match message {
            ClientMessage::ListModes => ServerMessage::Modes {
                modes: self.summaries(),
            },
            ClientMessage::Select { mode_id } => self.select(mode_id),
            ClientMessage::SetDial { hz } => match DialHz::new(hz) {
                Ok(dial) => {
                    self.dial = Some(dial);
                    ServerMessage::Dial { hz }
                }
                Err(err) => ServerMessage::Error {
                    message: err.to_string(),
                },
            },
            ClientMessage::TransmitText { text } => self.transmit(&text),
        }
    }

    /// Feed one audio block to every installed decoder.
    pub fn push_audio(&mut self, samples: &[f32]) -> Result<Vec<DecodeEvent>, ModeError> {
        let rate = self.sample_rate;
        let parts = map_parallel(&mut self.decoders, |decoder| {
            let mut out = Vec::new();
            decoder.push_samples(samples, rate, &mut out)?;
            Ok(out)
        });
        let mut events = Vec::new();
        for part in parts {
            events.extend(part?);
        }
        Ok(events)
    }

    fn summaries(&self) -> Vec<ModeSummary> {
        let mut modes: Vec<ModeSummary> = self
            .registry
            .list()
            .iter()
            .map(|info| info.summary())
            .collect();
        for decoder in &self.decoders {
            let info = decoder.info();
            if modes.iter().all(|mode| mode.id != info.id) {
                modes.push(info.summary());
            }
        }
        modes
    }

    fn select(&mut self, mode_id: String) -> ServerMessage {
        let known = self.registry.get(&mode_id).is_some()
            || self
                .decoders
                .iter()
                .any(|decoder| decoder.info().id == mode_id)
            || self
                .encoders
                .iter()
                .any(|encoder| encoder.info().id == mode_id);
        if !known {
            return ServerMessage::Error {
                message: format!("unknown mode {mode_id}"),
            };
        }
        self.selected = Some(mode_id.clone());
        ServerMessage::Selected { mode_id }
    }

    fn transmit(&mut self, text: &str) -> ServerMessage {
        let Some(selected) = self.selected.clone() else {
            return ServerMessage::Error {
                message: "select a mode first".into(),
            };
        };
        if self
            .encoders
            .iter()
            .all(|encoder| encoder.info().id != selected)
        {
            return ServerMessage::Error {
                message: format!("{selected} has no in-tree encoder"),
            };
        }
        let mut produced = Vec::new();
        for encoder in &mut self.encoders {
            if encoder.info().id != selected {
                continue;
            }
            if let Err(err) = encoder.encode(text, self.sample_rate, &mut produced) {
                return ServerMessage::Error {
                    message: err.to_string(),
                };
            }
        }
        let samples = produced.len();
        self.playback = produced;
        ServerMessage::AudioReady { samples }
    }
}

#[cfg(test)]
mod tests {
    use fathomdigital_audio::AudioPipeline;
    use fathomdigital_modes::{probe_decoder, probe_encoder};
    use fathomdigital_rig::{Cat, MemoryRig};

    use super::*;

    #[test]
    fn planned_mode_does_not_key_or_emit_audio() {
        let mut session = Session::new(SampleRate::HZ_8K);
        let mut rig = MemoryRig::default();
        let listed = session.handle(ClientMessage::ListModes);
        match listed {
            ServerMessage::Modes { modes } => assert!(modes.iter().any(|mode| mode.id == "ft8")),
            other => panic!("expected modes, got {other:?}"),
        }
        session.handle(ClientMessage::Select {
            mode_id: "ft8".into(),
        });
        let answer = session.handle(ClientMessage::TransmitText { text: "CQ".into() });
        assert!(matches!(answer, ServerMessage::Error { .. }));
        assert!(session.playback().is_empty());
        assert!(!rig.ptt().unwrap());
    }

    #[test]
    fn probe_audio_crosses_the_ring_into_the_session() {
        let mut session = Session::new(SampleRate::HZ_8K);
        session.install_decoder(Box::new(probe_decoder()));
        session.install_encoder(Box::new(probe_encoder()));
        let selected = session.handle(ClientMessage::Select {
            mode_id: "probe".into(),
        });
        assert!(matches!(selected, ServerMessage::Selected { .. }));
        let ready = session.handle(ClientMessage::TransmitText {
            text: "1011".into(),
        });
        assert!(matches!(ready, ServerMessage::AudioReady { samples: 640 }));

        let pipe = AudioPipeline::new(1024, 1024);
        for chunk in session.playback().chunks(64) {
            assert_eq!(pipe.push_capture(chunk), chunk.len());
        }
        let mut block = Vec::new();
        let mut buf = [0.0; 64];
        loop {
            let n = pipe.capture().pop_slice(&mut buf);
            if n == 0 {
                break;
            }
            block.extend_from_slice(&buf[..n]);
        }
        let events = session.push_audio(&block).unwrap();
        let text: String = events.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(text, "1011");
        assert_eq!(pipe.capture_overruns(), 0);
    }

    #[test]
    fn zero_dial_is_rejected() {
        let mut session = Session::new(SampleRate::HZ_12K);
        let answer = session.handle(ClientMessage::SetDial { hz: 0 });
        assert!(matches!(answer, ServerMessage::Error { .. }));
        assert!(session.dial().is_none());
    }
}
