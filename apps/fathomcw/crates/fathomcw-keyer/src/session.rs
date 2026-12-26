//! One keyer for a panel: open it unarmed, watch what it does, close it.

use std::collections::VecDeque;
use std::sync::Arc;

use fathom_client::StationAt;
use parking_lot::Mutex;
use serde::Serialize;

use crate::{identity, Event, Keyer, KeyerConfig, Requests, StationSource, ToneOut};

/// Lines kept for the panel.
const LINES: usize = 50;

/// What a panel shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendStatus {
    pub open: bool,
    pub armed: bool,
    pub connected: bool,
    /// The last word from the station.
    pub station: String,
    /// The message on the air.
    pub sending: Option<String>,
    pub waiting: usize,
    /// What happened, newest last.
    pub lines: VecDeque<String>,
    /// Why it could not be armed, or that it is no longer armed.
    #[serde(skip)]
    pub off: Option<String>,
}

impl SendStatus {
    fn note(&mut self, line: String) {
        self.lines.push_back(line);
        if self.lines.len() > LINES {
            self.lines.pop_front();
        }
    }

    fn hear(&mut self, event: &Event) {
        match event {
            Event::Armed => (self.armed, self.off) = (true, None),
            Event::Disarmed => (self.armed, self.off) = (false, Some(event.to_string())),
            Event::NotArmed(_) => (self.armed, self.off) = (false, Some(event.to_string())),
            Event::Queued(_) => self.waiting += 1,
            Event::Sending(m) => {
                self.waiting = self.waiting.saturating_sub(1);
                self.sending = Some(m.to_string());
            }
            Event::Changed(m) => self.sending = Some(m.to_string()),
            // One that never started was still waiting.
            Event::Sent(_) | Event::Stopped(..) if self.sending.take().is_none() => {
                self.waiting = self.waiting.saturating_sub(1);
            }
            _ => {}
        }
    }
}

/// Dropping it stops at once, unkeys, then leaves the station.
struct Running {
    keyer: Keyer,
    _requests: Requests,
}

/// The keyer of a panel, if one is open. Copies share it.
#[derive(Clone, Default)]
pub struct Sending {
    running: Arc<Mutex<Option<Running>>>,
    /// Of the keyer now running. Each has its own, so a late word from one
    /// that was closed changes nothing.
    current: Arc<Mutex<Arc<Mutex<SendStatus>>>>,
}

impl Sending {
    /// Start a keyer unarmed on the station `at` an address or of the chosen radio, after closing the one
    /// before. `others` lets other suite apps ask it for messages. `log` hears
    /// every line the panel gets.
    ///
    /// # Errors
    ///
    /// A setting is out of range, `at` is not loopback, or a thread could
    /// not start.
    pub fn open(
        &self,
        config: KeyerConfig,
        at: impl Into<StationAt>,
        others: bool,
        card: impl FnMut() -> Result<Box<dyn ToneOut>, String> + Send + 'static,
        log: impl Fn(&str) + Clone + Send + 'static,
    ) -> Result<(), String> {
        self.close();
        let who = identity();
        let at = at.into();
        let source = StationSource {
            at: at.clone(),
            who: who.clone(),
        };
        let mut running = self.running.lock();
        // Another open got here first. Two keyers must never run.
        drop(running.take());
        let status = Arc::new(Mutex::new(SendStatus {
            open: true,
            station: "looking for the station".into(),
            ..SendStatus::default()
        }));
        let (heard, tell) = (Arc::clone(&status), log.clone());
        let keyer = Keyer::start(config, Box::new(source), card, move |event| {
            let mut status = heard.lock();
            status.hear(&event);
            // The next line says what became of one that waits.
            if !matches!(event, Event::Queued(_)) {
                let line = event.to_string();
                tell(&line);
                status.note(line);
            }
        })?;
        let said = Arc::clone(&status);
        let requests = Requests::start(at, who, &keyer, others, move |what| {
            let line = format!("station: {what}");
            log(&line);
            let mut status = said.lock();
            status.connected = what == "connected to the station";
            status.station = what.into();
            status.note(line);
        })
        .map_err(|err| err.to_string())?;
        *running = Some(Running {
            keyer,
            _requests: requests,
        });
        *self.current.lock() = status;
        Ok(())
    }

    /// Stop at once, unkey and forget the messages.
    pub fn close(&self) {
        let running = self.running.lock().take();
        drop(running);
        *self.current.lock() = Arc::default();
    }

    #[must_use]
    pub fn status(&self) -> SendStatus {
        let current = Arc::clone(&self.current.lock());
        let status = current.lock().clone();
        status
    }

    /// Use the keyer, if one is open.
    pub fn with(&self, act: impl FnOnce(&Keyer)) {
        if let Some(running) = &*self.running.lock() {
            act(&running.keyer);
        }
    }
}
