// SPDX-License-Identifier: GPL-2.0-or-later

//! The transmit side of a tracking lease (station API 1.14): split, the
//! transmit frequency and mode, and a CTCSS tone, on the one VFO that the
//! operator named. Nothing here keys.
//!
//! What the radio had before is kept from the first command on, and put back
//! when the lease ends. No command is sent while the radio says that it
//! transmits, so a radio that swaps its VFOs to be read never does it then.

use fathom_ipc::{RigSnapshot, TrackingStep, UplinkStep};
use fathom_rig::rigctld::Client;

/// What the radio had before the lease.
#[derive(Clone, Debug, Default)]
struct Prior {
    split: bool,
    split_vfo: String,
    freq_hz: Option<u64>,
    mode: Option<(String, i64)>,
    tone: Option<Tone>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tone {
    dhz: u32,
    on: bool,
}

/// The uplink that is set on the radio, if any.
#[derive(Debug, Default)]
pub(crate) struct Uplink {
    vfo: String,
    prior: Option<Prior>,
    mode: Option<String>,
    tone: Option<Tone>,
}

impl Uplink {
    pub(crate) fn new(vfo: &str) -> Self {
        Self {
            vfo: vfo.to_string(),
            ..Self::default()
        }
    }

    pub(crate) fn vfo(&self) -> &str {
        &self.vfo
    }

    /// Give up on putting it back.
    pub(crate) fn forget(&mut self) {
        *self = Self::new(&self.vfo);
    }

    /// Whether the radio still has something that has to be put back.
    pub(crate) fn is_set(&self) -> bool {
        self.prior.is_some()
    }

    /// Take one step. `Ok(false)` means that the radio transmits and nothing
    /// was sent. After an error the prior state is still known, so
    /// [`Uplink::restore`] can undo what was done.
    pub(crate) fn step(
        &mut self,
        client: &mut Client,
        snap: &mut RigSnapshot,
        step: &UplinkStep,
    ) -> Result<bool, String> {
        if keyed(client)? {
            return Ok(false);
        }
        let first = self.prior.is_none();
        if first {
            self.take(client, snap.freq_hz)?;
        } else {
            // The operator has turned the transmit dial: it stays there, and
            // the app hears where it is.
            let now = tx_freq(client)?;
            if step
                .from_hz
                .is_some_and(|from| now.abs_diff(from) > TrackingStep::SAME_DIAL_HZ)
            {
                snap.tx_freq_hz = now;
                return Ok(true);
            }
        }
        set(client, &format!("I {}", step.to_hz))?;
        if let Some(mode) = &step.mode {
            if self.mode.as_ref() != Some(mode) {
                set(client, &format!("X {mode} 0"))?;
                self.mode = Some(mode.clone());
            }
        }
        let tone = Tone {
            dhz: step.tone_dhz.unwrap_or(0),
            on: step.tone_dhz.is_some(),
        };
        // Without a tone in the first step the radio's own is left alone.
        if tone.on && self.tone != Some(tone) || !tone.on && self.tone.is_some_and(|t| t.on) {
            self.set_tone(client, tone)?;
        }
        // The radio may round.
        snap.split = true;
        snap.tx_freq_hz = tx_freq(client)?;
        if first {
            let now = client.frequency().map_err(text)?;
            if (now - snap.freq_hz as f64).abs() > TrackingStep::SAME_DIAL_HZ as f64 {
                return Err("setting the uplink moved the receive dial. Check --uplink-vfo".into());
            }
        }
        Ok(true)
    }

    /// Read what the radio has, and turn split on.
    fn take(&mut self, client: &mut Client, receive_hz: u64) -> Result<(), String> {
        if vfo(client).is_ok_and(|now| same_vfo(&now, &self.vfo)) {
            return Err(format!(
                "{} is the VFO that receives, so it cannot be the uplink. Check --uplink-vfo",
                self.vfo
            ));
        }
        if receive_hz == 0 {
            return Err("the receive dial is not known yet".into());
        }
        let lines = client.command("s", 2).map_err(text)?;
        self.prior = Some(Prior {
            split: lines[0].trim() == "1",
            split_vfo: lines[1].trim().to_string(),
            ..Prior::default()
        });
        set(client, &format!("S 1 {}", self.vfo))?;
        let freq = tx_freq(client)?;
        let lines = client.command("x", 2).map_err(text)?;
        if let Some(prior) = &mut self.prior {
            prior.freq_hz = Some(freq);
            prior.mode = Some((lines[0].clone(), lines[1].trim().parse().unwrap_or(0)));
        }
        Ok(())
    }

    /// A tone belongs to the selected VFO, so the uplink's is selected for
    /// that long. The receiving one is selected again whatever happens.
    fn set_tone(&mut self, client: &mut Client, tone: Tone) -> Result<(), String> {
        let receiving = vfo(client)
            .map_err(|_| "the radio does not say which VFO is selected, so the tone cannot be set on the uplink alone".to_string())?;
        let selected = set(client, &format!("V {}", self.vfo));
        let done = selected.and_then(|()| {
            if self.prior.as_ref().is_some_and(|p| p.tone.is_none()) {
                let before = read_tone(client)?;
                if let Some(prior) = &mut self.prior {
                    prior.tone = Some(before);
                }
            }
            write_tone(client, tone)
        });
        let back = set(client, &format!("V {receiving}"));
        self.tone = Some(tone);
        done.and(back)
    }

    /// Put back what the radio had. `Ok(false)` means that it transmits, and
    /// this has to be asked again.
    pub(crate) fn restore(
        &mut self,
        client: &mut Client,
        snap: &mut RigSnapshot,
    ) -> Result<bool, String> {
        let Some(prior) = self.prior.clone() else {
            return Ok(true);
        };
        if keyed(client)? {
            return Ok(false);
        }
        if let Some(tone) = prior.tone {
            self.set_tone(client, tone)?;
        }
        if let Some(hz) = prior.freq_hz {
            set(client, &format!("I {hz}"))?;
        }
        if let Some((mode, passband)) = &prior.mode {
            set(client, &format!("X {mode} {passband}"))?;
        }
        // Hamlib can report "None" before split has ever been used, but
        // rejects it in S. Turn split off on the VFO used for this lease.
        let vfo = if !prior.split && prior.split_vfo == "None" {
            &self.vfo
        } else {
            &prior.split_vfo
        };
        set(client, &format!("S {} {vfo}", u8::from(prior.split)))?;
        snap.split = prior.split;
        snap.tx_freq_hz = prior.freq_hz.filter(|_| prior.split).unwrap_or(0);
        self.forget();
        Ok(true)
    }
}

/// A radio that will not say whether it transmits cannot have its uplink set.
fn keyed(client: &mut Client) -> Result<bool, String> {
    client.ptt().map_err(|err| {
        format!("the radio does not say whether it transmits, so its uplink stays as it is: {err}")
    })
}

fn tx_freq(client: &mut Client) -> Result<u64, String> {
    let line = client.command("i", 1).map_err(text)?;
    let hz: f64 = line[0]
        .trim()
        .parse()
        .map_err(|_| format!("the radio's transmit frequency is '{}'", line[0]))?;
    Ok(hz.round().max(0.0) as u64)
}

fn read_tone(client: &mut Client) -> Result<Tone, String> {
    let dhz = client.command("c", 1).map_err(text)?;
    let on = client.command("u TONE", 1).map_err(text)?;
    Ok(Tone {
        dhz: dhz[0].trim().parse().unwrap_or(0),
        on: on[0].trim() == "1",
    })
}

fn write_tone(client: &mut Client, tone: Tone) -> Result<(), String> {
    if tone.dhz > 0 {
        set(client, &format!("C {}", tone.dhz))?;
    }
    set(client, &format!("U TONE {}", u8::from(tone.on)))
}

pub(crate) fn vfo(client: &mut Client) -> Result<String, String> {
    let line = client.command("v", 1).map_err(text)?;
    Ok(line[0].trim().to_string())
}

/// Hamlib has two names for each side.
pub(crate) fn same_vfo(a: &str, b: &str) -> bool {
    let side = |vfo: &str| match vfo {
        "Main" | "MainA" | "VFOA" => "a",
        "Sub" | "SubA" | "VFOB" => "b",
        _ => "",
    };
    a == b || (!side(a).is_empty() && side(a) == side(b))
}

pub(crate) fn set(client: &mut Client, command: &str) -> Result<(), String> {
    client.command(command, 1).map(|_| ()).map_err(text)
}

#[allow(clippy::needless_pass_by_value)]
pub(crate) fn text(err: std::io::Error) -> String {
    err.to_string()
}
