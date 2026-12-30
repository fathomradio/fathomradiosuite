// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio's other dial (station API 1.26), when the operator named its VFO
//! with `--second-vfo`.
//!
//! rigctld reads and sets the selected VFO, so the other one has to be
//! selected for that long. That moves the transmitter too on some radios.
//! Each look therefore asks first whether the radio transmits, does nothing
//! then, and selects the first VFO again whatever happens. While that has not
//! worked yet, the station neither tunes nor keys. The lock on the radio is
//! held from the question to the end, and keying waits for the same lock.

use std::time::{Duration, Instant};

use fathom_ipc::SecondDial;
use fathom_rig::rigctld::Client;

use crate::radio::{check_mode, check_vfo, hz_from_f64};
use crate::uplink::{same_vfo, set, text, vfo};

/// How often it is read.
const LOOK_EVERY: Duration = Duration::from_secs(3);
/// The same after a change that failed, so that the reason can be read.
const REFUSED: Duration = Duration::from_secs(10);
/// The same after a problem.
const PROBLEM_EVERY: Duration = Duration::from_secs(30);

/// What a look or a change came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Visit<T> {
    Done(T),
    /// The radio transmits. Nothing was sent.
    Transmits,
    /// The operator has selected this VFO, so it is the first dial now.
    Selected,
}

#[derive(Debug, Default)]
pub(crate) struct Second {
    /// Empty when there is none.
    vfo: String,
    /// What has to be selected again.
    back: Option<String>,
    last: Option<(u64, String)>,
    selected: bool,
    read: Option<Instant>,
    due: Option<Instant>,
    problem: Option<String>,
}

impl Second {
    pub(crate) fn new(vfo: &str) -> Self {
        Self {
            vfo: vfo.into(),
            ..Self::default()
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        !self.vfo.is_empty()
    }

    /// Whether the first VFO still has to be selected again.
    pub(crate) fn is_astray(&self) -> bool {
        self.back.is_some()
    }

    pub(crate) fn is_due(&self) -> bool {
        self.is_on() && self.due.is_none_or(|due| Instant::now() >= due)
    }

    pub(crate) fn report(&self) -> Option<SecondDial> {
        let (freq_hz, mode) = self.last.clone().unwrap_or_default();
        self.is_on().then(|| SecondDial {
            vfo: self.vfo.clone(),
            freq_hz,
            mode,
            selected: self.selected,
            age_ms: self
                .read
                .map(|at| u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)),
            problem: self.problem.clone(),
        })
    }

    /// Select the first VFO again when that is still to be done.
    pub(crate) fn bring_home(&mut self, client: &mut Client) -> Result<(), String> {
        let Some(back) = &self.back else {
            return Ok(());
        };
        if keyed(client)? {
            return Err("the radio transmits while its other VFO is selected".into());
        }
        set(client, &format!("V {back}"))?;
        self.back = None;
        Ok(())
    }

    /// Select the other VFO for as long as `work` takes.
    fn visit<T>(
        &mut self,
        client: &mut Client,
        work: impl FnOnce(&mut Client) -> Result<T, String>,
    ) -> Result<Visit<T>, String> {
        if keyed(client)? {
            return Ok(Visit::Transmits);
        }
        self.bring_home(client)?;
        let first = vfo(client)?;
        if check_vfo(&first).is_err() {
            return Err("the radio does not say which VFO is selected".into());
        }
        self.selected = same_vfo(&first, &self.vfo);
        if self.selected {
            return Ok(Visit::Selected);
        }
        // Noted first: a command that failed may have been carried out.
        self.back = Some(first.clone());
        let done = set(client, &format!("V {}", self.vfo)).and_then(|()| work(client));
        let back = set(client, &format!("V {first}"));
        if back.is_ok() {
            self.back = None;
        }
        match (done, back) {
            (_, Err(err)) => Err(format!(
                "{first} could not be selected again, so the station does not transmit: {err}"
            )),
            (done, Ok(())) => done.map(Visit::Done),
        }
    }

    /// Read it when it is due.
    pub(crate) fn look(&mut self, client: &mut Client) -> Result<(), String> {
        match self.visit(client, read) {
            Ok(Visit::Done(at)) => self.note(at),
            // What was read before is still the best that is known.
            Ok(Visit::Transmits) => self.due = Some(Instant::now() + LOOK_EVERY),
            Ok(Visit::Selected) => {
                self.problem = None;
                self.due = Some(Instant::now() + LOOK_EVERY);
            }
            Err(err) => return Err(self.fail(err)),
        }
        Ok(())
    }

    /// Set it. The frequency that it had comes back when the mode is refused.
    pub(crate) fn set(
        &mut self,
        client: &mut Client,
        hz: u64,
        mode: Option<&str>,
    ) -> Result<(), String> {
        let done = self.try_set(client, hz, mode);
        self.told(done)
    }

    /// Exchange the two dials with the radio's own command.
    pub(crate) fn swap(&mut self, client: &mut Client) -> Result<(), String> {
        let done = self.try_swap(client);
        self.told(done)
    }

    fn told(&mut self, done: Result<(), String>) -> Result<(), String> {
        done.map_err(|err| {
            let err = self.fail(err);
            self.due = Some(Instant::now() + REFUSED);
            err
        })
    }

    fn try_set(&mut self, client: &mut Client, hz: u64, mode: Option<&str>) -> Result<(), String> {
        if let Some(mode) = mode {
            check_mode(mode)?;
        }
        let done = self.visit(client, |client| {
            let before = read(client)?;
            let change = set(client, &format!("F {hz}")).and_then(|()| match mode {
                Some(mode) => set(client, &format!("M {mode} 0")),
                None => Ok(()),
            });
            if let Err(err) = change {
                let _ = set(client, &format!("F {}", before.0));
                return Err(err);
            }
            read(client)
        })?;
        match done {
            Visit::Done(at) => {
                self.note(at);
                Ok(())
            }
            Visit::Transmits => Err("the radio transmits".into()),
            Visit::Selected => Err(format!("{} is the selected VFO", self.vfo)),
        }
    }

    fn try_swap(&mut self, client: &mut Client) -> Result<(), String> {
        let before = match self.visit(client, read)? {
            Visit::Done(at) => at,
            Visit::Transmits => return Err("the radio transmits".into()),
            Visit::Selected => return Err(format!("{} is the selected VFO", self.vfo)),
        };
        let first = read(client)?;
        client
            .command("G XCHG", 1)
            .map_err(|_| "this radio has no command that swaps its dials".to_string())?;
        if read(client)?.0 != before.0 {
            return Err("the radio did not swap its dials".into());
        }
        self.note(first);
        // Read again soon: a radio may keep some of it.
        self.due = Some(Instant::now());
        Ok(())
    }

    fn note(&mut self, at: (u64, String)) {
        self.last = Some(at);
        self.problem = None;
        self.read = Some(Instant::now());
        self.due = Some(Instant::now() + LOOK_EVERY);
    }

    fn fail(&mut self, err: String) -> String {
        self.problem = Some(err.clone());
        self.due = Some(Instant::now() + PROBLEM_EVERY);
        err
    }

    /// A radio that is read without selecting anything.
    pub(crate) fn noted(&mut self, read: Result<u64, String>) {
        match read {
            Ok(hz) => self.note((hz, String::new())),
            Err(err) => {
                self.fail(err);
            }
        }
    }
}

fn read(client: &mut Client) -> Result<(u64, String), String> {
    let hz = client.frequency().map_err(text)?;
    let hz = hz_from_f64(hz).ok_or("the radio gave no frequency")?;
    Ok((hz, client.mode().map_err(text)?.0))
}

fn keyed(client: &mut Client) -> Result<bool, String> {
    client.ptt().map_err(|err| {
        format!(
            "the radio does not say whether it transmits, so its other VFO is left alone: {err}"
        )
    })
}
